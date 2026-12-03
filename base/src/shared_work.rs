//! Work that formulas share within a pass.
//!
//! Formulas filled down a column often compute the same array from the same
//! absolute ranges, and differ only in what they pick from it: in
//! `=LET(rows, Data!$A$2:$A$1000=$A2, FILTER(LABEL(Data!$E$2:$E$1000), rows))`
//! every row builds `LABEL(Data!$E$2:$E$1000)` again. The array an expression
//! like that gives depends only on what it names, so the first formula of a
//! pass computes it and the others take it (`Model::shared_array_value`).
//!
//! An expression is shared under a key that spells it out with every
//! variable it uses replaced by what it reads at that point. A variable the
//! expression binds itself, a LET name or a LAMBDA parameter, is spelled as
//! the binding it resolves to, found the way the evaluation finds it: a LET
//! value sees the names bound before it, not its own, and the body sees them
//! all. Any other variable is spelled by its value: a range by its corners, a
//! number or a text by itself, a LAMBDA by its parameters and body, an array
//! that an earlier binding took from this store by that binding's key. LET
//! and LAMBDA give their variables new numbers each time they run, so
//! expressions are compared by what they say, not by where they are. An expression that
//! names a cell relative to the formula, asks where it is (`ROW`, `CELL`,
//! `INDIRECT` and the like), changes on its own (`RAND`, `NOW`), uses a
//! defined name or a table, or reads no cell at all is not shared.
//!
//! Each formula that takes a shared array gets the record the first one made
//! while computing it: the cells and areas it read (`Dependencies`) and the
//! rectangles it read empty (`seen_ranges`), so an edit to one of those cells
//! runs every one of them again, and a spill into them restarts the pass for
//! each. A computation that read an array's cells, intersected a range with
//! the formula's own row or column, met a loop, read a formula whose
//! evaluation met one (`Evaluation::met_loop`), or was abandoned is not
//! kept: whether a loop is found while the computation runs, or earlier,
//! depends on where the recursion unwinds.
//! The areas go on record first and a cell they cover is not kept one by one,
//! as for the formula that computed it: put on record cell by cell, the
//! 32,600 cells of `Data!$C$2:$C$16301*Data!$D$2:$D$16301` cost each taker
//! 271 ms.
//!
//! The store lives for one pass and is emptied when the pass ends.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;

use crate::calc_result::CalcResult;
use crate::evaluation::{key, Area, CellKey, SeenRange};
use crate::expressions::parser::{ArrayNode, NamedVariable, Node};
use crate::expressions::types::CellReferenceIndex;
use crate::functions::Function;
use crate::model::Model;

/// Functions whose result depends on where the formula is, or that change
/// on their own: an expression that calls one is never shared.
const UNSHARED: [Function; 15] = [
    Function::Row,
    Function::Column,
    Function::Cell,
    Function::Indirect,
    Function::Offset,
    Function::Formulatext,
    Function::Sheet,
    Function::Sheets,
    Function::Info,
    Function::Now,
    Function::Today,
    Function::Rand,
    Function::Randbetween,
    Function::Randarray,
    Function::Hyperlink,
];

/// The fewest cells the ranges of an expression must cover for it to be
/// shared: one, so an expression that reads no cell is computed where it is.
/// A larger threshold was measured and bought nothing: on a workbook of
/// 99,540 cells whose summaries share arrays of 40, 200 and 16,300 cells, a
/// full evaluation took 2.9 to 3.2 s for every threshold from 1 to 1,024
/// cells, and on srcs-master the sort's evaluation was the same from 1 to
/// 256, while 1,024 lost 12,160 of its 19,509 takes.
const FEWEST_SHARED_CELLS: i64 = 1;

/// The most bytes the store of one pass holds, counted by `stored_bytes` and
/// `SharedWork::charged`: the elements of each array with their text, the
/// key, the record of what was read, the slots of the table that holds them
/// and the list of LET bindings, at the capacity they grew to. A workbook with
/// many different shared expressions would otherwise keep every one of them
/// until the pass ends. Past it an array is computed and not kept, and a LET
/// variable is not bound to the key it took its array under, as with no
/// sharing.
const MOST_SHARED_BYTES: usize = 64 << 20;

/// The slots a hash table that can hold `capacity` entries has, when no
/// entry was ever taken out: the capacity of a table of up to eight slots
/// is one less than its slots, and of a larger one seven eighths of them.
fn table_slots(capacity: usize) -> usize {
    match capacity {
        0 => 0,
        1..=7 => capacity + 1,
        _ => capacity / 7 * 8,
    }
}

/// What the table of kept arrays holds with `slots` slots: each slot and
/// its control byte, and a group of control bytes more.
fn table_bytes(slots: usize) -> usize {
    match slots {
        0 => 0,
        _ => slots * (std::mem::size_of::<(Arc<str>, Shared)>() + 1) + 16,
    }
}

/// The slots the table of kept arrays has after one more entry: a full
/// table doubles, and an empty one starts with four.
fn grown_slots(slots: usize) -> usize {
    (2 * slots).max(4)
}

/// What one place in the list of LET bindings holds.
const BINDING_BYTES: usize = std::mem::size_of::<(usize, Arc<str>)>();

/// What the first formula that computed a shared array put on record.
#[derive(Default, Clone)]
pub(crate) struct Capture {
    /// The formula whose reads are captured.
    reader: Option<CellKey>,
    cells: Vec<CellKey>,
    areas: Vec<Area>,
    empty: Vec<(u32, i32, i32, i32, i32)>,
    /// Set when the computation did something that makes its result belong
    /// to this formula alone.
    own: bool,
}

/// A shared array and the record that goes with it.
pub(crate) struct Shared {
    array: Vec<Vec<ArrayNode>>,
    record: Capture,
}

/// The store of shared work of one pass.
pub(crate) struct SharedWork {
    /// The fewest cells the ranges of an expression must cover for it to be
    /// shared, or `None` to share nothing. Tests compare evaluating with
    /// and without sharing.
    pub(crate) fewest_cells: Option<i64>,
    /// The most bytes the store of a pass holds (`MOST_SHARED_BYTES`).
    pub(crate) most_bytes: usize,
    /// The arrays kept, by key. Entries are never taken out before the
    /// store is emptied.
    arrays: HashMap<Arc<str>, Shared>,
    /// What the entries of `arrays` are charged (`stored_bytes`).
    bytes: usize,
    /// Captures in progress, innermost last.
    captures: Vec<Capture>,
    /// The key under which each variable bound by LET took its array from
    /// this store, with the variable's number. The key is the entry's own,
    /// not a copy. The list keeps the capacity it grew to when bindings go,
    /// and is charged for it (`charged`).
    bound: Vec<(usize, Arc<str>)>,
    /// How many times a formula took an array computed by another. For tests
    /// and tuning.
    pub(crate) taken: usize,
    /// What the last store that held anything was charged when it was
    /// emptied, and what its allocations held (`retained`).
    #[cfg(test)]
    pub(crate) last_pass: (usize, usize),
    /// Set by a test to have the store check, after every change, what it
    /// is charged against what its allocations hold (`peak`).
    #[cfg(test)]
    pub(crate) watched: bool,
    /// The most the store was charged and held at once while watched, and
    /// the most it held beyond its charge.
    #[cfg(test)]
    pub(crate) peak: Peak,
}

/// See `SharedWork::peak`.
#[cfg(test)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct Peak {
    pub(crate) charged: usize,
    pub(crate) retained: usize,
    pub(crate) uncharged: usize,
}

impl Default for SharedWork {
    fn default() -> Self {
        SharedWork {
            fewest_cells: Some(FEWEST_SHARED_CELLS),
            most_bytes: MOST_SHARED_BYTES,
            arrays: HashMap::new(),
            bytes: 0,
            captures: Vec::new(),
            bound: Vec::new(),
            taken: 0,
            #[cfg(test)]
            last_pass: (0, 0),
            #[cfg(test)]
            watched: false,
            #[cfg(test)]
            peak: Peak::default(),
        }
    }
}

impl SharedWork {
    /// An empty store that shares expressions reading
    /// `fewest_shared_cells` cells or more, none if `None`, and holds at
    /// most `most_shared_bytes`.
    pub(crate) fn with_settings(settings: &crate::evaluation::EvaluationSettings) -> Self {
        SharedWork {
            fewest_cells: settings.fewest_shared_cells,
            most_bytes: settings.most_shared_bytes,
            #[cfg(test)]
            watched: settings.shared_watched,
            ..SharedWork::default()
        }
    }

    /// What the store is charged: its entries, the table that holds them and
    /// the list of bindings, both at the capacity they grew to.
    fn charged(&self) -> usize {
        self.bytes
            + table_bytes(table_slots(self.arrays.capacity()))
            + self.bound.capacity() * BINDING_BYTES
    }

    /// Whether the store may keep another array whose entry takes `bytes`:
    /// what it is charged then, with the table of arrays grown if it is
    /// full, stays within `most_bytes`.
    fn has_room_for(&self, bytes: usize) -> bool {
        let slots = table_slots(self.arrays.capacity());
        let table_after = if self.arrays.len() >= self.arrays.capacity() {
            table_bytes(grown_slots(slots))
        } else {
            table_bytes(slots)
        };
        self.charged() - table_bytes(slots) + table_after + bytes <= self.most_bytes
    }

    /// The key the LET variable numbered `binding` took its array under.
    pub(crate) fn bound(&self, binding: usize) -> Option<&Arc<str>> {
        self.bound
            .iter()
            .find(|(id, _)| *id == binding)
            .map(|(_, key)| key)
    }

    /// Keeps that the LET variable numbered `binding` took its array from
    /// the store under `key`, the entry's own key, unless the list of
    /// bindings would have to grow past what the store may hold. A full list
    /// grows to twice its capacity, four at first. A variable that is not
    /// bound is spelled by its value, an array, which keeps the expressions
    /// that use it from being shared.
    fn bind(&mut self, binding: usize, key: Arc<str>) {
        if let Some(place) = self.bound.iter_mut().find(|(id, _)| *id == binding) {
            place.1 = key;
            return;
        }
        let capacity = self.bound.capacity();
        if self.bound.len() == capacity {
            let grown = (2 * capacity).max(4);
            if self.charged() + (grown - capacity) * BINDING_BYTES > self.most_bytes {
                return;
            }
            self.bound.reserve_exact(grown - self.bound.len());
        }
        self.bound.push((binding, key));
        self.watch();
    }

    /// Under test, when watched, notes what the store is charged against
    /// what it holds (`peak`).
    fn watch(&mut self) {
        #[cfg(test)]
        if self.watched {
            let charged = self.charged();
            let retained = self.retained();
            self.peak.charged = self.peak.charged.max(charged);
            self.peak.retained = self.peak.retained.max(retained);
            self.peak.uncharged = self.peak.uncharged.max(retained.saturating_sub(charged));
        }
    }

    pub(crate) fn clear(&mut self) {
        #[cfg(test)]
        let last_pass = if self.arrays.is_empty() {
            self.last_pass
        } else {
            (self.charged(), self.retained())
        };
        *self = SharedWork {
            fewest_cells: self.fewest_cells,
            most_bytes: self.most_bytes,
            taken: self.taken,
            #[cfg(test)]
            last_pass,
            #[cfg(test)]
            watched: self.watched,
            #[cfg(test)]
            peak: self.peak,
            ..SharedWork::default()
        };
    }

    /// What the store's allocations hold, in bytes: the slots of its tables,
    /// at the capacity they grew to, and every buffer of what they hold, at
    /// its capacity.
    #[cfg(test)]
    fn retained(&self) -> usize {
        let entries: usize = self
            .arrays
            .iter()
            .map(|(key, shared)| {
                key.len()
                    + 2 * std::mem::size_of::<usize>()
                    + shared.array.capacity() * std::mem::size_of::<Vec<ArrayNode>>()
                    + shared
                        .array
                        .iter()
                        .map(|row| {
                            row.capacity() * std::mem::size_of::<ArrayNode>()
                                + row
                                    .iter()
                                    .map(|element| match element {
                                        ArrayNode::String(text) => text.capacity(),
                                        _ => 0,
                                    })
                                    .sum::<usize>()
                        })
                        .sum::<usize>()
                    + shared.record.cells.capacity() * std::mem::size_of::<CellKey>()
                    + shared.record.areas.capacity() * std::mem::size_of::<Area>()
                    + shared.record.empty.capacity()
                        * std::mem::size_of::<(u32, i32, i32, i32, i32)>()
            })
            .sum();
        table_bytes(table_slots(self.arrays.capacity()))
            + entries
            + self.bound.capacity() * BINDING_BYTES
    }

    /// Notes that `reader` read `cell`, for every capture made on its behalf.
    pub(crate) fn read_cell(&mut self, reader: CellKey, cell: CellKey) {
        for capture in &mut self.captures {
            if capture.reader == Some(reader) {
                capture.cells.push(cell);
            }
        }
    }

    /// Notes that `reader` read `area`.
    pub(crate) fn read_area(&mut self, reader: CellKey, area: Area) {
        for capture in &mut self.captures {
            if capture.reader == Some(reader) {
                capture.areas.push(area);
            }
        }
    }

    /// Notes that `reader` read a rectangle as empty.
    pub(crate) fn read_empty(&mut self, reader: CellKey, rectangle: (u32, i32, i32, i32, i32)) {
        for capture in &mut self.captures {
            if capture.reader == Some(reader) {
                capture.empty.push(rectangle);
            }
        }
    }

    /// Forgets that the LET variable numbered `id` took its array from the
    /// store: the number is given to another variable next.
    pub(crate) fn unbind(&mut self, id: usize) {
        if let Some(place) = self.bound.iter().position(|(bound, _)| *bound == id) {
            self.bound.swap_remove(place);
        }
    }

    /// Marks every capture in progress as belonging to its formula alone.
    pub(crate) fn make_own(&mut self) {
        for capture in &mut self.captures {
            capture.own = true;
        }
    }
}

/// Spells out `node` into `out`, the key of `Model::shared_key`.
struct Spelling<'m, 'a> {
    model: &'m Model<'a>,
    out: String,
    cells: i64,
    /// The bindings in scope that the expression made itself, LAMBDA
    /// parameters and LET names, innermost last. A name the expression binds
    /// is spelled as its place here, so two expressions that differ only in
    /// what they call their own variables are the same.
    local: Vec<String>,
    lambdas: HashSet<usize>,
}

impl Spelling<'_, '_> {
    fn node(&mut self, node: &Node) -> Option<()> {
        use Node::*;
        match node {
            ReferenceKind {
                sheet_index,
                absolute_row: true,
                absolute_column: true,
                row,
                column,
                ..
            } => {
                self.cells += 1;
                write!(self.out, "R{sheet_index}:{row}:{column}").ok()
            }
            RangeKind {
                sheet_index,
                absolute_row1: true,
                absolute_column1: true,
                row1,
                column1,
                absolute_row2: true,
                absolute_column2: true,
                row2,
                column2,
                ..
            } => {
                self.cells += i64::from(row2 - row1 + 1) * i64::from(column2 - column1 + 1);
                write!(self.out, "A{sheet_index}:{row1}:{column1}:{row2}:{column2}").ok()
            }
            BooleanKind(value) => write!(self.out, "B{value}").ok(),
            NumberKind(value) => write!(self.out, "N{}", value.to_bits()).ok(),
            StringKind(text) => write!(self.out, "S{}:{text}", text.len()).ok(),
            ErrorKind(error) => write!(self.out, "E{error:?}").ok(),
            EmptyArgKind => write!(self.out, "_").ok(),
            ArrayKind(rows) => write!(self.out, "Y{rows:?}").ok(),
            FunctionKind { kind, args } => {
                if UNSHARED.contains(kind) {
                    return None;
                }
                write!(self.out, "F{kind:?}(").ok()?;
                if *kind == Function::Let {
                    let declared = args.len().saturating_sub(1) / 2;
                    let before = self.local.len();
                    let mut declaring: Option<&str> = None;
                    for (index, arg) in args.iter().enumerate() {
                        match arg {
                            NamedVariableKind { name, .. }
                                if index % 2 == 0 && index / 2 < declared =>
                            {
                                declaring = Some(name);
                                self.out.push_str("D,");
                            }
                            arg => {
                                self.node(arg)?;
                                self.out.push(',');
                                if let Some(name) = declaring.take() {
                                    self.local.push(name.to_owned());
                                }
                            }
                        }
                    }
                    self.local.truncate(before);
                } else {
                    for arg in args {
                        self.node(arg)?;
                        self.out.push(',');
                    }
                }
                self.out.push(')');
                Some(())
            }
            OpRangeKind { left, right } => self.pair("r", left, right),
            OpConcatenateKind { left, right } => self.pair("&", left, right),
            OpSumKind { kind, left, right } => self.pair(&format!("{kind:?}"), left, right),
            OpProductKind { kind, left, right } => self.pair(&format!("{kind:?}"), left, right),
            OpPowerKind { left, right } => self.pair("^", left, right),
            CompareKind { kind, left, right } => self.pair(&format!("{kind:?}"), left, right),
            UnaryKind { kind, right } => {
                write!(self.out, "U{kind:?}(").ok()?;
                self.node(right)?;
                self.out.push(')');
                Some(())
            }
            LambdaDefKind { parameters, body } => {
                let before = self.local.len();
                self.out.push_str("L(");
                for parameter in parameters {
                    self.parameter(parameter)?;
                }
                self.node(body)?;
                self.local.truncate(before);
                self.out.push(')');
                Some(())
            }
            LambdaCallKind { lambda, args } => {
                self.out.push_str("C(");
                self.node(lambda)?;
                for arg in args {
                    self.out.push(',');
                    self.node(arg)?;
                }
                self.out.push(')');
                Some(())
            }
            NamedVariableKind { name, id } => self.variable(name, *id),
            NamedFunctionKind {
                id: Some(id),
                name,
                args,
            } => {
                self.out.push_str("C(");
                self.variable(name, Some(*id))?;
                for arg in args {
                    self.out.push(',');
                    self.node(arg)?;
                }
                self.out.push(')');
                Some(())
            }
            _ => None,
        }
    }

    /// A parameter of a LAMBDA, which the body binds: by whether a call may
    /// leave it out. The body spells it by its place (`variable`).
    fn parameter(&mut self, parameter: &NamedVariable) -> Option<()> {
        self.local.push(parameter.name.clone());
        self.out
            .push_str(if parameter.is_optional { "P?," } else { "P," });
        Some(())
    }

    fn pair(&mut self, operator: &str, left: &Node, right: &Node) -> Option<()> {
        write!(self.out, "O{operator}(").ok()?;
        self.node(left)?;
        self.out.push(',');
        self.node(right)?;
        self.out.push(')');
        Some(())
    }

    /// A variable, as the binding it reads. One that already has a number
    /// was bound outside the expression, by a LET or a LAMBDA call that
    /// enclosed it and gave the number to every use of the name it did not
    /// shadow: it is spelled by its value. One without is bound inside the
    /// expression, to the innermost binding of its exact name in scope,
    /// which is how the evaluation will number it: it is spelled by that
    /// binding's place. A name bound nowhere is not shared.
    fn variable(&mut self, name: &str, id: Option<u32>) -> Option<()> {
        let Some(id) = id else {
            let place = self.local.iter().rposition(|bound| bound == name)?;
            return write!(self.out, "V{place}").ok();
        };
        let id = id as usize;
        if let Some(bound) = self.model.evaluation.shared.bound(id) {
            return write!(self.out, "K{}:{bound}", bound.len()).ok();
        }
        match self.model.variable_stack.get(&id)? {
            CalcResult::Range { left, right } => {
                let (left, right) = (*left, *right);
                if left.sheet != right.sheet {
                    return None;
                }
                self.cells +=
                    i64::from(right.row - left.row + 1) * i64::from(right.column - left.column + 1);
                write!(
                    self.out,
                    "A{}:{}:{}:{}:{}",
                    left.sheet, left.row, left.column, right.row, right.column
                )
                .ok()
            }
            CalcResult::Number(value) => write!(self.out, "N{}", value.to_bits()).ok(),
            CalcResult::String(text) => write!(self.out, "S{}:{text}", text.len()).ok(),
            CalcResult::Boolean(value) => write!(self.out, "B{value}").ok(),
            CalcResult::EmptyCell => {
                self.out.push('e');
                Some(())
            }
            CalcResult::EmptyArg => {
                self.out.push('o');
                Some(())
            }
            CalcResult::Lambda(lambda) => {
                let lambda = *lambda;
                if !self.lambdas.insert(lambda) {
                    return None;
                }
                let (parameters, body) = self.model.lambdas.get(&lambda)?;
                let before = self.local.len();
                self.out.push_str("L(");
                for parameter in parameters {
                    self.parameter(parameter)?;
                }
                self.node(body)?;
                self.local.truncate(before);
                self.lambdas.remove(&lambda);
                self.out.push(')');
                Some(())
            }
            CalcResult::Array(_) | CalcResult::Error { .. } => None,
        }
    }
}

/// What keeping `array` under `key`, with `record`, costs the store, in
/// bytes, besides its slot in the table: what the allocations hold, with
/// every buffer at its capacity, and the key with the counts its `Arc`
/// keeps. `record` is compacted before it is kept, so its capacity is its
/// length.
fn stored_bytes(key: &str, array: &[Vec<ArrayNode>], record: &Capture) -> usize {
    let elements: usize = array
        .iter()
        .map(|row| {
            row.capacity() * std::mem::size_of::<ArrayNode>()
                + row
                    .iter()
                    .map(|element| match element {
                        ArrayNode::String(text) => text.capacity(),
                        _ => 0,
                    })
                    .sum::<usize>()
        })
        .sum();
    elements
        + std::mem::size_of_val(array)
        + key.len()
        + 2 * std::mem::size_of::<usize>()
        + record.cells.capacity() * std::mem::size_of::<CellKey>()
        + record.areas.capacity() * std::mem::size_of::<Area>()
        + record.empty.capacity() * std::mem::size_of::<(u32, i32, i32, i32, i32)>()
}

impl Model<'_> {
    /// The key under which the array `node` gives may be shared within the
    /// pass, or `None` when it may not (see the module's description).
    fn shared_key(&self, node: &Node) -> Option<String> {
        if !self.evaluation.in_pass
            || !matches!(
                node,
                Node::FunctionKind { .. }
                    | Node::NamedFunctionKind { id: Some(_), .. }
                    | Node::LambdaCallKind { .. }
                    | Node::OpConcatenateKind { .. }
                    | Node::OpSumKind { .. }
                    | Node::OpProductKind { .. }
                    | Node::CompareKind { .. }
            )
        {
            return None;
        }
        let fewest_cells = self.evaluation.shared.fewest_cells?;
        let mut spelling = Spelling {
            model: self,
            out: String::new(),
            cells: 0,
            local: Vec::new(),
            lambdas: HashSet::new(),
        };
        spelling.node(node)?;
        (spelling.cells >= fewest_cells).then_some(spelling.out)
    }

    /// The value of `node` for the formula at `cell`, taken from the work
    /// shared within the pass when another formula already computed it, and
    /// kept there when it is an array this one computes. Otherwise evaluates
    /// it as `evaluate_node_in_context` does. `binding` is the number of the
    /// LET variable the value is bound to, if any.
    pub(crate) fn shared_array_value(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
        binding: Option<usize>,
    ) -> Option<CalcResult> {
        if self.evaluation.abandoning() {
            return None;
        }
        let reader = self.evaluation.stack.last().map(|cell| key(*cell))?;
        let shared_key = self.shared_key(node)?;
        if let Some((kept_key, shared)) = self
            .evaluation
            .shared
            .arrays
            .get_key_value(shared_key.as_str())
        {
            let kept_key = Arc::clone(kept_key);
            let array = shared.array.clone();
            let record = shared.record.clone();
            for area in record.areas {
                self.evaluation.dependencies.add_area(reader, area);
                self.evaluation.shared.read_area(reader, area);
            }
            for cell in record.cells {
                self.evaluation.dependencies.add_cell(reader, cell);
                self.evaluation.shared.read_cell(reader, cell);
            }
            for (sheet, row1, column1, row2, column2) in record.empty {
                self.record_seen_empty_range(sheet, row1, column1, row2, column2);
            }
            self.evaluation.shared.taken += 1;
            if let Some(binding) = binding {
                self.evaluation.shared.bind(binding, kept_key);
            }
            return Some(CalcResult::Array(array));
        }
        self.evaluation.shared.captures.push(Capture {
            reader: Some(reader),
            ..Capture::default()
        });
        let value = match binding {
            Some(_) => self.evaluate_node_with_reference(node, cell),
            None => self.evaluate_node_in_context(node, cell),
        };
        let mut record = self.evaluation.shared.captures.pop().unwrap_or_default();
        let areas = &record.areas;
        record
            .cells
            .retain(|cell| !areas.iter().any(|area| area.contains(*cell)));
        record.cells.shrink_to_fit();
        record.areas.shrink_to_fit();
        record.empty.shrink_to_fit();
        let met_loop = &self.evaluation.met_loop;
        let read_a_loop = record.cells.iter().any(|cell| met_loop.contains(cell))
            || met_loop
                .iter()
                .any(|cell| record.areas.iter().any(|area| area.contains(*cell)));
        let kept = !record.own && !read_a_loop && !self.evaluation.abandoning();
        if let (true, CalcResult::Array(array)) = (kept, &value) {
            let bytes = stored_bytes(&shared_key, array, &record);
            let store = &mut self.evaluation.shared;
            if store.has_room_for(bytes) {
                store.bytes += bytes;
                let shared_key: Arc<str> = Arc::from(shared_key);
                store.arrays.insert(
                    Arc::clone(&shared_key),
                    Shared {
                        array: array.clone(),
                        record,
                    },
                );
                store.watch();
                if let Some(binding) = binding {
                    store.bind(binding, shared_key);
                }
            }
        }
        Some(value)
    }

    /// Notes, for the shared work in progress, that the formula running now
    /// read the rectangle as empty on behalf of `root` (`SeenRange`).
    pub(crate) fn note_empty_read_for_sharing(&mut self, range: &SeenRange) {
        if let Some(reader) = self.evaluation.stack.last().map(|cell| key(*cell)) {
            self.evaluation.shared.read_empty(
                reader,
                (
                    range.sheet,
                    range.row1,
                    range.column1,
                    range.row2,
                    range.column2,
                ),
            );
        }
    }
}
