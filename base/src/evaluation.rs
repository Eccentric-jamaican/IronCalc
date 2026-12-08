//! Evaluation of every formula in the workbook.
//!
//! The algorithm in short:
//!
//! * A **pass** is the plain top-down recursion: to evaluate a cell, evaluate
//!   the cells it reads as it meets them. A cell met while it is already being
//!   evaluated closes a cycle. Dynamic array anchors are evaluated first, in a
//!   remembered order, then every formula of every sheet.
//! * A dynamic array writes cells other than its own, and which ones is only
//!   known once it has run. Anything that read one of those positions earlier
//!   in the pass read the wrong thing. So the pass records what formulas saw
//!   at the positions they read, and when an anchor is about to contradict a
//!   record, the pass is **abandoned and started again with that anchor
//!   before the cells that read it**. Each restart is a fact learned about
//!   the sheet, "this anchor runs before that reader"; the driver keeps the
//!   facts and orders the anchors by them. A restart can only happen when
//!   the order breaks a fact not yet known, so there are at most `n²` of
//!   them, and a loop of anchors reading each other's areas shows up as a
//!   cycle among the facts. An anchor whose own inputs read its area is
//!   circular for the rest of the pass, and stores `#CIRC!` instead of
//!   spilling; an array that later writes what it read restarts the pass.
//! * A full evaluation first removes every dynamic array's spill cells, so it
//!   starts from the formulas and values alone. Which array gets a cell two
//!   of them want, and which cells of a loop store `#CIRC!`, is decided from
//!   there by natural order, whatever an earlier evaluation left. An
//!   evaluation of changed cells that meets such a decision leaves it to a
//!   full evaluation.
//!
//! * The recursion is bounded, in formulas and in stack. When it would go
//!   deeper it **unwinds**: the formulas in progress end without storing
//!   anything but stay on the stack, still `Evaluating`. The outermost one
//!   then **replays** the stack from the top, the deepest cell first, as often
//!   as it takes. A long chain of formulas therefore costs memory and about
//!   one extra run per cell instead of overflowing the stack of the thread.
//!
//! A full evaluation always starts from natural order. The order its restarts
//! arrive at survives for the evaluations of changed cells that follow.
//!
//! Nothing here depends on the order in which cells are visited, only the
//! amount of work does.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::calc_result::CalcResult;
use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::token::Error;
use crate::expressions::types::CellReferenceIndex;
use crate::functions::binary_search::SearchValues;
use crate::model::Model;
use crate::types::{ArrayKind, Cell, FormulaValue, Worksheet};

/// The hasher of the maps the evaluation keeps about positions. Their keys are
/// three small integers and every formula looks several of them up, which
/// made the default hasher, built to resist chosen keys, a fifth of the cost
/// of an evaluation. This one multiplies and rotates, a word at a time.
#[derive(Default, Clone, Copy)]
pub(crate) struct KeyHasher(u64);

impl std::hash::Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u32(*byte as u32);
        }
    }

    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_i32(&mut self, i: i32) {
        self.write_u32(i as u32);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub(crate) type KeyBuild = std::hash::BuildHasherDefault<KeyHasher>;

/// `(sheet, row, column)`: a position in the workbook.
pub(crate) type CellKey = (u32, i32, i32);

pub(crate) fn key(cell: CellReferenceIndex) -> CellKey {
    (cell.sheet, cell.row, cell.column)
}

/// What the evaluation needs to know about a formula cell in order to run it
/// and to store its result: everything but its value. A few numbers, copied
/// out of the cell, so that the sheet is not borrowed while the formula runs
/// and the cell does not have to be cloned.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FormulaCell {
    /// Index of the formula in the parsed formulas of the sheet.
    pub(crate) f: i32,
    /// Style index.
    pub(crate) s: i32,
    /// For the anchor of an array: whether it is dynamic, and the area
    /// `(width, height)` it occupies now.
    pub(crate) array: Option<(bool, (i32, i32))>,
}

impl FormulaCell {
    /// `None` if the cell does not hold a formula.
    pub(crate) fn of(cell: &Cell) -> Option<FormulaCell> {
        match cell {
            Cell::CellFormula { f, s, .. } => Some(FormulaCell {
                f: *f,
                s: *s,
                array: None,
            }),
            Cell::ArrayFormula { f, s, r, kind, .. } => Some(FormulaCell {
                f: *f,
                s: *s,
                array: Some((matches!(kind, ArrayKind::Dynamic), *r)),
            }),
            _ => None,
        }
    }
}

/// The state of a formula cell within the current pass. Absent means it has
/// not been evaluated yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CellState {
    Evaluating,
    Evaluated,
}

/// What a formula found at a position when it read it, as far as spills are
/// concerned. A spill written into a position seen `Empty`, or a spill cell
/// removed from a position seen `Occupied`, contradicts the reader.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Seen {
    Empty,
    Occupied,
}

/// What was seen at one position in the current pass: the root of the
/// recursion that first read it as empty, and the root of the recursion on
/// whose behalf an array was first blocked by it. Both can be set for the
/// same position: a leftover spill cell of the anchor being evaluated is read
/// as empty on its behalf, and then blocks an array evaluated on demand
/// inside it. Keeping only the first record would let the anchor remove the
/// cell without contradicting the blocked array.
///
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct SeenRecord {
    pub(crate) empty: Option<CellReferenceIndex>,
    pub(crate) occupied: Option<CellReferenceIndex>,
}

/// A rectangle read as empty on behalf of `root`, in one go. A function that
/// walks a whole column or row visits only the sheet's used area; the rest of
/// the range holds nothing, and the formula depends on it all the same. That
/// remainder is one record, not one per cell, so a whole-column read costs a
/// single entry beyond the cells it visits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SeenRange {
    pub(crate) root: CellReferenceIndex,
    pub(crate) sheet: u32,
    pub(crate) row1: i32,
    pub(crate) column1: i32,
    pub(crate) row2: i32,
    pub(crate) column2: i32,
}

impl SeenRange {
    fn contains(&self, (sheet, row, column): CellKey) -> bool {
        sheet == self.sheet
            && (self.row1..=self.row2).contains(&row)
            && (self.column1..=self.column2).contains(&column)
    }
}

/// A rectangle of cells a formula read as one range.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Area {
    pub(crate) sheet: u32,
    pub(crate) row1: i32,
    pub(crate) column1: i32,
    pub(crate) row2: i32,
    pub(crate) column2: i32,
}

impl Area {
    pub(crate) fn contains(&self, (sheet, row, column): CellKey) -> bool {
        sheet == self.sheet
            && (self.row1..=self.row2).contains(&row)
            && (self.column1..=self.column2).contains(&column)
    }

    /// The area of one cell.
    fn cell((sheet, row, column): CellKey) -> Area {
        Area {
            sheet,
            row1: row,
            column1: column,
            row2: row,
            column2: column,
        }
    }

    /// The area an array of `width` by `height` takes from `anchor`.
    fn spilled_from(anchor: CellReferenceIndex, width: i32, height: i32) -> Area {
        Area {
            sheet: anchor.sheet,
            row1: anchor.row,
            column1: anchor.column,
            row2: anchor.row + height - 1,
            column2: anchor.column + width - 1,
        }
    }

    fn meets(&self, other: &Area) -> bool {
        self.sheet == other.sheet
            && self.row1 <= other.row2
            && other.row1 <= self.row2
            && self.column1 <= other.column2
            && other.column1 <= self.column2
    }

    fn size(&self) -> i64 {
        (self.row2 - self.row1 + 1) as i64 * (self.column2 - self.column1 + 1) as i64
    }

    fn cells(&self) -> impl Iterator<Item = CellKey> + '_ {
        (self.row1..=self.row2)
            .flat_map(move |row| (self.column1..=self.column2).map(move |c| (self.sheet, row, c)))
    }
}

/// What one formula read the last time it ran: the single cells, and the
/// ranges. A cell read inside a range already recorded is not recorded again,
/// so walking a range costs one entry.
/// Rows of one block of `AreaIndex`.
const BLOCK_ROWS: i32 = 64;
/// An area taller than this is kept by column, not by block.
const TALL_ROWS: i32 = 1024;
/// An area wider than this is kept by sheet.
const WIDE_COLUMNS: i32 = 64;

/// Where the areas formulas read lie, so that the areas meeting a cell are
/// found without walking all of them. A small area is kept in every block of
/// `BLOCK_ROWS` rows of every column it covers; a tall one in every column
/// it covers; a wide one with its sheet. Finding the areas that meet a cell
/// looks in one block, one column and one sheet.
#[derive(Default, Debug)]
struct AreaIndex {
    blocks: HashMap<(u32, i32, i32), Vec<Area>, KeyBuild>,
    columns: HashMap<(u32, i32), Vec<Area>, KeyBuild>,
    sheets: HashMap<u32, Vec<Area>, KeyBuild>,
}

enum Slot {
    Blocks,
    Columns,
    Sheet,
}

impl AreaIndex {
    fn slot(area: &Area) -> Slot {
        if area.column2 - area.column1 >= WIDE_COLUMNS {
            Slot::Sheet
        } else if area.row2 - area.row1 >= TALL_ROWS {
            Slot::Columns
        } else {
            Slot::Blocks
        }
    }

    fn lists(&mut self, area: &Area, mut each: impl FnMut(&mut Vec<Area>)) {
        match Self::slot(area) {
            Slot::Sheet => each(self.sheets.entry(area.sheet).or_default()),
            Slot::Columns => {
                for column in area.column1..=area.column2 {
                    each(self.columns.entry((area.sheet, column)).or_default());
                }
            }
            Slot::Blocks => {
                for column in area.column1..=area.column2 {
                    for block in area.row1 / BLOCK_ROWS..=area.row2 / BLOCK_ROWS {
                        each(self.blocks.entry((area.sheet, column, block)).or_default());
                    }
                }
            }
        }
    }

    fn insert(&mut self, area: Area) {
        self.lists(&area, |list| list.push(area));
    }

    fn remove(&mut self, area: Area) {
        self.lists(&area, |list| {
            if let Some(position) = list.iter().position(|kept| *kept == area) {
                list.swap_remove(position);
            }
        });
    }

    /// Calls `found` with every area kept that meets the cell, once each.
    fn meeting_cell(&self, (sheet, row, column): CellKey, found: &mut impl FnMut(&Area)) {
        let cell = Area::cell((sheet, row, column));
        let lists = [
            self.blocks.get(&(sheet, column, row / BLOCK_ROWS)),
            self.columns.get(&(sheet, column)),
            self.sheets.get(&sheet),
        ];
        for area in lists.into_iter().flatten().flatten() {
            if area.meets(&cell) {
                found(area);
            }
        }
    }
}

#[derive(Default, Debug, Clone)]
pub(crate) struct Reads {
    cells: Box<[CellKey]>,
    areas: Box<[Area]>,
}

fn pushed<T: Copy>(list: &mut Box<[T]>, item: T) {
    let mut grown = Vec::with_capacity(list.len() + 1);
    grown.extend_from_slice(list);
    grown.push(item);
    *list = grown.into_boxed_slice();
}

#[derive(Debug, Clone)]
enum Readers {
    One(CellKey),
    Many(HashSet<CellKey, KeyBuild>),
}

impl Readers {
    fn insert(&mut self, formula: CellKey) {
        match self {
            Readers::One(first) if *first == formula => {}
            Readers::One(first) => {
                let mut all = HashSet::default();
                all.insert(*first);
                all.insert(formula);
                *self = Readers::Many(all);
            }
            Readers::Many(all) => {
                all.insert(formula);
            }
        }
    }

    fn remove(&mut self, formula: CellKey) -> bool {
        match self {
            Readers::One(first) => *first == formula,
            Readers::Many(all) => {
                all.remove(&formula);
                all.is_empty()
            }
        }
    }

    fn iter(&self) -> impl Iterator<Item = CellKey> + '_ {
        let (one, many) = match self {
            Readers::One(first) => (Some(*first), None),
            Readers::Many(all) => (None, Some(all.iter().copied())),
        };
        one.into_iter().chain(many.into_iter().flatten())
    }
}

fn add_reader<K: std::hash::Hash + Eq>(
    readers: &mut HashMap<K, Readers, KeyBuild>,
    read: K,
    formula: CellKey,
) -> bool {
    match readers.entry(read) {
        std::collections::hash_map::Entry::Occupied(mut held) => {
            held.get_mut().insert(formula);
            false
        }
        std::collections::hash_map::Entry::Vacant(free) => {
            free.insert(Readers::One(formula));
            true
        }
    }
}

impl Reads {
    fn include(&self, cell: CellKey) -> bool {
        self.cells.contains(&cell) || self.areas.iter().any(|area| area.contains(cell))
    }

    /// Whether any of `cells` is among these reads.
    fn meet(&self, cells: &HashSet<CellKey, KeyBuild>) -> bool {
        self.cells.iter().any(|cell| cells.contains(cell))
            || self.areas.iter().any(|area| {
                if area.size() <= cells.len() as i64 {
                    area.cells().any(|cell| cells.contains(&cell))
                } else {
                    cells.iter().any(|cell| area.contains(*cell))
                }
            })
    }
}

/// What the record of reads held about the formulas of one sheet, by their
/// row and column on it: what each read, and the area and need of each array.
#[derive(Default, Debug)]
pub(crate) struct SheetRecord {
    reads: HashMap<(i32, i32), Reads>,
    outputs: Vec<((i32, i32), Area)>,
    needs: Vec<((i32, i32), Area)>,
    reached_by: Vec<(CellKey, CellKey)>,
}

/// The record of a sheet just deleted, kept so that undoing the delete runs
/// again only the formulas of the sheet whose reads changed meanwhile
/// (`Model::sheet_filled`). It holds while nothing moves cells or sheets and
/// no full evaluation runs; each evaluation of changed cells adds what it
/// changed to `changed`.
#[derive(Debug)]
pub(crate) struct KeptSheet {
    /// The `sheet_id` of the deleted sheet.
    pub(crate) sheet_id: u32,
    /// Where it was.
    pub(crate) index: u32,
    record: SheetRecord,
    /// The anchor order before the delete.
    anchor_order: Vec<CellReferenceIndex>,
    /// Every cell an evaluation of changed cells changed or ran since the
    /// delete, the delete's own evaluation included, at the places cells had
    /// before it: the sheets after the deleted one one place further on.
    changed: HashSet<CellKey, KeyBuild>,
}

/// Which formula read what, as found while the formulas ran. A full
/// evaluation records it for every formula; an evaluation of changed cells
/// (`Model::evaluate_changed`) replaces it for the formulas it runs again.
/// What a formula reads is found as it runs, so a reference built from data
/// (`INDIRECT`, `OFFSET`) is recorded like any other, and so is only the
/// branch of an `IF` that ran.
#[derive(Default, Debug)]
pub(crate) struct Dependencies {
    /// Whether every formula's reads are on record: set by a full evaluation
    /// that met no loop and no contest, cleared by anything that moves cells
    /// or changes names. Which cells of a loop store `#CIRC!`, and which array
    /// gets a cell two of them want, depend on the order a full evaluation
    /// runs formulas in, and an edit anywhere can change that order: a
    /// formula earlier in the sheet that starts reading one of the arrays
    /// makes it run sooner. So while either is on the sheet, every evaluation
    /// is a full one.
    pub(crate) complete: bool,
    reads: HashMap<CellKey, Reads, KeyBuild>,
    cell_readers: HashMap<CellKey, Readers, KeyBuild>,
    area_readers: HashMap<Area, Readers, KeyBuild>,
    /// Where the keys of `area_readers` lie.
    index: AreaIndex,
    /// The area each array anchor occupied when it last ran, its own cell
    /// included: the spill of a dynamic array, `(1, 1)` when it holds one
    /// value or is blocked, the fixed area of a CSE array. A change to the
    /// anchor's result changes every cell of it, so whoever reads one of them
    /// depends on the anchor.
    outputs: HashMap<CellKey, Area, KeyBuild>,
    /// The area each dynamic anchor's array needed when it last ran. Whether
    /// the array spills depends on what those cells hold, so a change to one
    /// of them runs the anchor again. Kept apart from what its formula reads:
    /// an anchor always needs its own spill, and that alone is not a loop.
    needs: HashMap<CellKey, Area, KeyBuild>,
}

impl Dependencies {
    pub(crate) fn clear(&mut self) {
        *self = Dependencies::default();
    }

    /// Drops what `formula` read, before it runs again or once it is gone,
    /// and gives it back.
    fn forget(&mut self, formula: CellKey) -> Option<Reads> {
        self.needs.remove(&formula);
        let reads = self.reads.remove(&formula)?;
        for cell in &reads.cells {
            if let Some(readers) = self.cell_readers.get_mut(cell) {
                if readers.remove(formula) {
                    self.cell_readers.remove(cell);
                }
            }
        }
        for area in &reads.areas {
            if let Some(readers) = self.area_readers.get_mut(area) {
                if readers.remove(formula) {
                    self.area_readers.remove(area);
                    self.index.remove(*area);
                }
            }
        }
        Some(reads)
    }

    pub(crate) fn add_cell(&mut self, formula: CellKey, cell: CellKey) {
        let reads = self.reads.entry(formula).or_default();
        if reads.areas.iter().any(|area| area.contains(cell)) || reads.cells.contains(&cell) {
            return;
        }
        pushed(&mut reads.cells, cell);
        add_reader(&mut self.cell_readers, cell, formula);
    }

    #[cfg(test)]
    pub(crate) fn sets_of_readers(&self) -> (usize, usize) {
        let sets = |all: &mut dyn Iterator<Item = &Readers>| {
            all.filter(|readers| matches!(readers, Readers::Many(_)))
                .count()
        };
        (
            sets(&mut self.cell_readers.values()),
            sets(&mut self.area_readers.values()),
        )
    }

    /// How many cells `formula` has on record one by one, outside the areas
    /// it read.
    #[cfg(test)]
    pub(crate) fn single_cells_read(&self, formula: CellKey) -> usize {
        self.reads
            .get(&formula)
            .map_or(0, |reads| reads.cells.len())
    }

    pub(crate) fn add_area(&mut self, formula: CellKey, area: Area) {
        let reads = self.reads.entry(formula).or_default();
        if reads.areas.contains(&area) {
            return;
        }
        pushed(&mut reads.areas, area);
        if add_reader(&mut self.area_readers, area, formula) {
            self.index.insert(area);
        }
    }

    /// Moves the record with the cells a shift moved, so that it stays true
    /// of every formula whose reads hold the same cells. A formula that read
    /// a cell the shift deleted, or a range that holds other cells now, is
    /// added to `dirty`, with its place after the shift: it has to run again.
    /// So is an anchor whose area or need holds other cells now. Formulas the
    /// shift deleted are dropped.
    fn displace(&mut self, shift: &impl Displacement, dirty: &mut Vec<CellKey>) {
        let old = std::mem::take(self);
        self.complete = old.complete;
        for (formula, reads) in old.reads {
            let Some(moved) = shift.place(formula) else {
                continue;
            };
            let mut changed = false;
            let mut cells = Vec::with_capacity(reads.cells.len());
            let mut areas: Vec<Area> = Vec::with_capacity(reads.areas.len());
            for cell in reads.cells {
                match shift.place(cell) {
                    Some(cell) => cells.push(cell),
                    None => changed = true,
                }
            }
            for area in reads.areas {
                let area = match shift.area(area) {
                    Fate::Kept(area) => area,
                    Fate::Resized(area) => {
                        changed = true;
                        area
                    }
                    Fate::Gone => {
                        changed = true;
                        continue;
                    }
                };
                if !areas.contains(&area) {
                    areas.push(area);
                }
            }
            if changed {
                dirty.push(moved);
            }
            let kept = Reads {
                cells: cells.into_boxed_slice(),
                areas: areas.into_boxed_slice(),
            };
            for cell in &kept.cells {
                add_reader(&mut self.cell_readers, *cell, moved);
            }
            for area in &kept.areas {
                if add_reader(&mut self.area_readers, *area, moved) {
                    self.index.insert(*area);
                }
            }
            self.reads.insert(moved, kept);
        }
        for (kept, old_areas) in [
            (&mut self.outputs, old.outputs),
            (&mut self.needs, old.needs),
        ] {
            for (anchor, area) in old_areas {
                let Some(moved) = shift.place(anchor) else {
                    continue;
                };
                match shift.area(area) {
                    Fate::Kept(area) => {
                        kept.insert(moved, area);
                    }
                    Fate::Resized(area) => {
                        kept.insert(moved, area);
                        dirty.push(moved);
                    }
                    Fate::Gone => dirty.push(moved),
                }
            }
        }
    }

    /// What the record holds about the formulas of `sheet`.
    fn of_sheet(
        &self,
        sheet: u32,
        reached_by: &HashMap<CellKey, CellKey, KeyBuild>,
    ) -> SheetRecord {
        let on = |(at, row, column): CellKey| (at == sheet).then_some((row, column));
        SheetRecord {
            reads: self
                .reads
                .iter()
                .filter_map(|(formula, reads)| Some((on(*formula)?, reads.clone())))
                .collect(),
            outputs: self
                .outputs
                .iter()
                .filter_map(|(anchor, area)| Some((on(*anchor)?, *area)))
                .collect(),
            needs: self
                .needs
                .iter()
                .filter_map(|(anchor, area)| Some((on(*anchor)?, *area)))
                .collect(),
            reached_by: reached_by
                .iter()
                .filter(|(formula, root)| formula.0 == sheet || root.0 == sheet)
                .map(|(formula, root)| (*formula, *root))
                .collect(),
        }
    }

    /// Puts back what `of_sheet` took, for the sheet now at `sheet`, its
    /// reads at the places they had then.
    fn put_back(&mut self, sheet: u32, record: &SheetRecord) {
        for ((row, column), reads) in &record.reads {
            let formula = (sheet, *row, *column);
            self.forget(formula);
            for area in &reads.areas {
                self.add_area(formula, *area);
            }
            for cell in &reads.cells {
                self.add_cell(formula, *cell);
            }
        }
        for ((row, column), area) in &record.outputs {
            self.outputs.insert((sheet, *row, *column), *area);
        }
        for ((row, column), area) in &record.needs {
            self.needs.insert((sheet, *row, *column), *area);
        }
    }

    /// The formulas that read a cell of `area`, themselves or within a range.
    fn readers_of(&self, area: Area) -> Vec<CellKey> {
        let mut readers: Vec<CellKey> = Vec::new();
        let mut met: HashSet<Area, KeyBuild> = HashSet::default();
        if area.size() <= self.cell_readers.len().max(self.area_readers.len()) as i64 {
            for cell in area.cells() {
                if let Some(by_cell) = self.cell_readers.get(&cell) {
                    readers.extend(by_cell.iter());
                }
                self.index.meeting_cell(cell, &mut |read| {
                    met.insert(*read);
                });
            }
        } else {
            for (cell, by_cell) in &self.cell_readers {
                if area.contains(*cell) {
                    readers.extend(by_cell.iter());
                }
            }
            met.extend(self.area_readers.keys().filter(|read| read.meets(&area)));
        }
        for read in &met {
            if let Some(by_area) = self.area_readers.get(read) {
                readers.extend(by_area.iter());
            }
        }
        readers
    }

    /// Whether `formula` read a cell of `areas`, or read a formula that did,
    /// and so on: the formulas whose values it is computed from. Unlike
    /// `dependents`, the spill areas and needs of other arrays are not
    /// followed. A formula that reads another array's spill depends on that
    /// array's area, and loops through areas are found by restarts
    /// (`RestartLog`), which blame every array on them.
    fn reaches(&self, areas: impl IntoIterator<Item = Area>, formula: CellKey) -> bool {
        let mut found: HashSet<CellKey, KeyBuild> = HashSet::default();
        let mut todo: Vec<Area> = areas.into_iter().collect();
        while let Some(area) = todo.pop() {
            for reader in self.readers_of(area) {
                if reader == formula {
                    return true;
                }
                if found.insert(reader) {
                    todo.push(Area::cell(reader));
                }
            }
        }
        false
    }

    /// Records the area `anchor` occupies after it ran (`outputs`).
    fn record_output(&mut self, anchor: CellKey, area: Area) {
        self.outputs.insert(anchor, area);
    }

    fn output(&self, anchor: CellKey) -> Option<Area> {
        self.outputs.get(&anchor).copied()
    }

    /// Every formula that read a cell of one of `areas`, or read a formula
    /// that did, and so on. A formula that is an array anchor changes the
    /// whole area it occupies, so the readers of that area are followed too,
    /// and an anchor whose array needs a cell of an area depends on it. The
    /// need of `apart` is left out.
    fn dependents(
        &self,
        areas: impl IntoIterator<Item = Area>,
        apart: Option<CellKey>,
    ) -> HashSet<CellKey, KeyBuild> {
        let mut found: HashSet<CellKey, KeyBuild> = HashSet::default();
        let mut todo: Vec<Area> = areas.into_iter().collect();
        while let Some(area) = todo.pop() {
            let mut readers = self.readers_of(area);
            for (anchor, need) in &self.needs {
                if need.meets(&area) && apart != Some(*anchor) {
                    readers.push(*anchor);
                }
            }
            for reader in readers {
                if found.insert(reader) {
                    todo.push(Area::cell(reader));
                    if let Some(output) = self.outputs.get(&reader) {
                        todo.push(*output);
                    }
                }
            }
        }
        found
    }
}

/// The direction lines are inserted or deleted in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Axis {
    Rows,
    Columns,
}

/// Lines inserted (`delta > 0`) or deleted (`delta < 0`) at `at` on one
/// sheet, as a map of where every cell goes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shift {
    pub(crate) sheet: u32,
    pub(crate) axis: Axis,
    pub(crate) at: i32,
    pub(crate) delta: i32,
}

/// A sheet inserted at or deleted from a position in the workbook, a sheet
/// renamed, or a sheet moved from one position to another, as a map of where
/// every cell goes. The cells of a deleted sheet go nowhere; the sheets after
/// an inserted or deleted one move one place along; a rename moves nothing;
/// the sheets between the two positions of a moved one move one place
/// towards the position it left.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SheetShift {
    Inserted(u32),
    Deleted(u32),
    Renamed,
    Moved { from: u32, to: u32 },
}

/// What moving cells does to the positions the evaluation keeps: where a
/// cell goes, and what happens to a rectangle of cells.
pub(crate) trait Displacement {
    fn place(&self, cell: CellKey) -> Option<CellKey>;
    fn area(&self, area: Area) -> Fate;
}

impl SheetShift {
    fn sheet(&self, sheet: u32) -> Option<u32> {
        match *self {
            SheetShift::Inserted(at) if sheet >= at => Some(sheet + 1),
            SheetShift::Deleted(at) if sheet == at => None,
            SheetShift::Deleted(at) if sheet > at => Some(sheet - 1),
            SheetShift::Moved { from, to } if sheet == from => Some(to),
            SheetShift::Moved { from, to } if from < sheet && sheet <= to => Some(sheet - 1),
            SheetShift::Moved { from, to } if to <= sheet && sheet < from => Some(sheet + 1),
            _ => Some(sheet),
        }
    }
}

impl Displacement for SheetShift {
    fn place(&self, (sheet, row, column): CellKey) -> Option<CellKey> {
        Some((self.sheet(sheet)?, row, column))
    }

    fn area(&self, area: Area) -> Fate {
        match self.sheet(area.sheet) {
            Some(sheet) => Fate::Kept(Area { sheet, ..area }),
            None => Fate::Gone,
        }
    }
}

impl Displacement for Shift {
    fn place(&self, cell: CellKey) -> Option<CellKey> {
        Shift::place(self, cell)
    }

    fn area(&self, area: Area) -> Fate {
        Shift::area(self, area)
    }
}

/// What a shift does to a rectangle of cells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fate {
    /// Every cell of it moved by the same amount, or none moved: it holds the
    /// same cells as before.
    Kept(Area),
    /// Lines were inserted inside it, or some of its lines deleted, or it was
    /// pushed past the end of the sheet: it holds other cells now.
    Resized(Area),
    /// Every line of it was deleted.
    Gone,
}

impl Shift {
    fn last(&self) -> i32 {
        match self.axis {
            Axis::Rows => LAST_ROW,
            Axis::Columns => LAST_COLUMN,
        }
    }

    /// The deleted lines, first and last, when lines are deleted.
    fn deleted(&self) -> Option<(i32, i32)> {
        (self.delta < 0).then(|| (self.at, self.at - self.delta - 1))
    }

    /// Where line `line` of the shifted sheet goes, or `None` when it is
    /// deleted or pushed past the end of the sheet.
    pub(crate) fn line(&self, line: i32) -> Option<i32> {
        if line < self.at {
            return Some(line);
        }
        if let Some((_, last_deleted)) = self.deleted() {
            if line <= last_deleted {
                return None;
            }
        }
        let moved = line + self.delta;
        (moved <= self.last()).then_some(moved)
    }

    /// Where the cell goes, or `None` when it is deleted.
    pub(crate) fn place(&self, (sheet, row, column): CellKey) -> Option<CellKey> {
        if sheet != self.sheet {
            return Some((sheet, row, column));
        }
        match self.axis {
            Axis::Rows => Some((sheet, self.line(row)?, column)),
            Axis::Columns => Some((sheet, row, self.line(column)?)),
        }
    }

    /// What happens to the lines `first..=last`: where they end up and
    /// whether they still hold the same cells, or `None` when all are deleted.
    pub(crate) fn span(&self, first: i32, last: i32) -> Option<(i32, i32, bool)> {
        let end = self.last();
        match self.deleted() {
            None => {
                if last < self.at {
                    Some((first, last, true))
                } else if first >= self.at {
                    let (moved_first, moved_last) = (first + self.delta, last + self.delta);
                    if moved_first > end {
                        None
                    } else {
                        Some((moved_first, moved_last.min(end), moved_last <= end))
                    }
                } else {
                    Some((first, (last + self.delta).min(end), false))
                }
            }
            Some((first_deleted, last_deleted)) => {
                if last < first_deleted {
                    Some((first, last, true))
                } else if first > last_deleted {
                    Some((first + self.delta, last + self.delta, true))
                } else {
                    let kept_first = if first < first_deleted {
                        first
                    } else {
                        first_deleted
                    };
                    let kept_last = if last > last_deleted {
                        last + self.delta
                    } else {
                        first_deleted - 1
                    };
                    (kept_last >= kept_first).then_some((kept_first, kept_last, false))
                }
            }
        }
    }

    pub(crate) fn area(&self, area: Area) -> Fate {
        if area.sheet != self.sheet {
            return Fate::Kept(area);
        }
        let (first, last) = match self.axis {
            Axis::Rows => (area.row1, area.row2),
            Axis::Columns => (area.column1, area.column2),
        };
        let Some((first, last, kept)) = self.span(first, last) else {
            return Fate::Gone;
        };
        let moved = match self.axis {
            Axis::Rows => Area {
                row1: first,
                row2: last,
                ..area
            },
            Axis::Columns => Area {
                column1: first,
                column2: last,
                ..area
            },
        };
        if kept {
            Fate::Kept(moved)
        } else {
            Fate::Resized(moved)
        }
    }
}

/// An evaluation of changed cells after a structural edit that would run this
/// many cells again or more, and more than half as many as the last full
/// evaluation ran formulas, evaluates everything instead. The cells counted
/// are the formulas and spills it would run, not the values the edit wrote.
/// A value edit does not cut over: the costs below were measured on
/// structural edits, whose moved ranges make most of a workbook run again
/// and can abandon a pass after it started. Run again
/// one by one, a formula costs about one and a half times what it costs in a
/// full evaluation: on a workbook of 12,624 formulas, inserting a row inside
/// the range every lookup reads ran 9,536 of them again in 4.2 s, where a full
/// evaluation takes 3.7 s, and deleting its first row gave up after starting
/// and took 4.7 s, where a full evaluation alone takes 2.1 s. Below this
/// number either way costs little, and running only what changed keeps the
/// list of changed cells short.
const MOST_TO_RUN_AGAIN_ALWAYS: usize = 1000;

/// Function names whose result changes without any cell changing, or that
/// look at more than the values of the cells they name. A formula with one of
/// them runs again whenever anything changes.
const VOLATILE: [&str; 7] = [
    "NOW(",
    "TODAY(",
    "RAND(",
    "RANDBETWEEN(",
    "RANDARRAY(",
    "CELL(",
    "INFO(",
];

/// Why the current pass is abandoned. In every case the pass starts again,
/// after the driver has learned what the restart says about the order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Restart {
    /// A spill cell of this anchor was read, on behalf of `reader`, before the
    /// anchor had run. The word "stale" means is a leftover from a previous evaluation.
    /// Example:
    /// A1 = SEQUENCE(1,1,5)
    /// B1 = SEQUENCE(3)
    /// The evaluation order in A1, B1, no restarts
    /// Then we switch A1 = SEQUENCE(1,1,B3)
    /// Then A1 reads B3 which is a leftover from the previous evaluation of B1.
    StaleRead {
        anchor: CellReferenceIndex,
        reader: CellReferenceIndex,
        cell: CellReferenceIndex,
    },
    /// What this anchor is about to write contradicts something read on behalf
    /// of `readers`, other cells: the anchor should have run before them.
    /// The same two formulas on a fresh sheet, with nothing spilled yet:
    /// A1 = SEQUENCE(1,1,B3)
    /// B1 = SEQUENCE(3)
    /// While evaluating natural order A1 reads B3 and takes note of that. When B1 evaluates it wants to write
    /// B3 and finds a conflict
    Conflict {
        anchor: CellReferenceIndex,
        readers: Vec<CellReferenceIndex>,
    },
    /// In an evaluation of changed cells, the spill cells this anchor gives
    /// up, held since an earlier evaluation, were read as occupied earlier in
    /// the pass, and no write of the anchor contradicts a read. What read them
    /// depended on cells a full evaluation, which starts without them, never
    /// has: the whole workbook is evaluated instead. A full evaluation never
    /// meets this, since no array holds a cell before it runs.
    StaleCells(CellReferenceIndex, Vec<CellKey>),
    /// In an evaluation of changed cells, this formula met something only a
    /// full evaluation decides the same way: it is on a loop, whose verdict
    /// can depend on the order cells are evaluated in, or it is an array whose
    /// spill changed cells that a formula evaluated earlier in the pass may
    /// have read through a formula that did not run. The whole workbook is
    /// evaluated instead.
    PartialPass(CellReferenceIndex),
    /// In an evaluation of changed cells, this anchor found a cell it wants
    /// held by another dynamic array (`Model::contests_a_cell`): which of the
    /// two gets it is left to a full evaluation.
    Contest(CellReferenceIndex),
}

impl Restart {
    fn anchor(&self) -> CellReferenceIndex {
        match self {
            Restart::StaleRead { anchor, .. }
            | Restart::Conflict { anchor, .. }
            | Restart::StaleCells(anchor, _)
            | Restart::PartialPass(anchor)
            | Restart::Contest(anchor) => *anchor,
        }
    }
}

/// The driver's memory of one evaluation: the facts learned about the order,
/// and the anchors marked circular.
///
/// Every pass starts from the same sheet, so a pass is a function of the
/// anchor order and of the circular set. A restart says that some readers
/// read an anchor's area before it ran: a fact, "the anchor runs before each
/// of them", that the current order breaks. The driver records the fact and
/// repairs the order so that every fact holds, moving the anchor and what
/// must precede it to just before the reader (`learn`). Since the order
/// always respects the known facts, every restart adds a fact that was not
/// known; there are at most `n(n-1)` of them. When a fact would close a
/// cycle, the anchors on the cycle read each other's areas and no order can
/// serve them: they are marked circular, at most `n` times.
/// A marked anchor runs no formula and, its stale cells dropped, writes and
/// blocks nothing, so it never restarts again. Stale-cell restarts drop at
/// least one cell each. Hence the loop ends, with no cap needed.
struct RestartLog {
    /// Anchors marked circular so far; passed to every pass.
    circular: Vec<CellKey>,
    /// `(a, r)`: `a` runs before `r`. Learned from restarts; never broken by
    /// the order; acyclic.
    facts: Vec<(CellReferenceIndex, CellReferenceIndex)>,
    /// Every restart of this evaluation.
    restarts: u32,
}

impl RestartLog {
    fn new() -> Self {
        RestartLog {
            circular: Vec::new(),
            facts: Vec::new(),
            restarts: 0,
        }
    }

    /// Records a restart: learns its facts, marks what it proves circular and
    /// reorders `order` to respect the facts. Returns the anchors newly
    /// marked circular.
    fn record(
        &mut self,
        restart: &Restart,
        order: &mut Vec<CellReferenceIndex>,
    ) -> Vec<CellReferenceIndex> {
        self.restarts += 1;
        let anchor = restart.anchor();
        let readers: Vec<CellReferenceIndex> = match restart {
            Restart::StaleRead { reader, .. } => vec![*reader],
            Restart::Conflict { readers, .. } => readers.clone(),
            Restart::StaleCells(..) | Restart::PartialPass(_) | Restart::Contest(_) => {
                return Vec::new()
            }
        };
        let mut newly_circular: Vec<CellReferenceIndex> = Vec::new();
        for reader in readers {
            if self.circular.contains(&key(anchor)) {
                break;
            }
            if self.circular.contains(&key(reader)) {
                // Marked while an earlier reader was learned: on a loop,
                // nothing to order it against.
                continue;
            }
            self.learn(anchor, reader, order, &mut newly_circular);
        }
        newly_circular
    }

    /// Learns that `anchor` runs before `reader`, one restart's fact. If the
    /// facts already place `reader` before `anchor`, the two are on a loop of
    /// anchors reading each other's areas, with everything the facts place
    /// between them: all of it is marked. Otherwise the fact is kept and the
    /// order repaired: `anchor`, and whatever the facts place before it, move
    /// from behind `reader` to just before it, in their present order.
    fn learn(
        &mut self,
        anchor: CellReferenceIndex,
        reader: CellReferenceIndex,
        order: &mut Vec<CellReferenceIndex>,
        newly_circular: &mut Vec<CellReferenceIndex>,
    ) {
        if reader == anchor {
            return;
        }
        let before_anchor = self.reachable(anchor, |a, r| (r, a));
        if before_anchor.contains(&reader) {
            let after_reader = self.reachable(reader, |a, r| (a, r));
            for cell in before_anchor {
                if after_reader.contains(&cell) {
                    self.mark(cell, newly_circular);
                }
            }
            return;
        }
        self.facts.push((anchor, reader));
        let Some(reader_position) = order.iter().position(|c| *c == reader) else {
            return;
        };
        let moved: Vec<CellReferenceIndex> = order[reader_position + 1..]
            .iter()
            .copied()
            .filter(|cell| before_anchor.contains(cell))
            .collect();
        order.retain(|cell| !moved.contains(cell));
        order.splice(reader_position..reader_position, moved);
    }

    /// Marks circular the arrays a complete pass found reading their own
    /// spill (`Model::arrays_fed_by_their_spills`), one restart.
    fn mark_fed(&mut self, fed: &[CellReferenceIndex]) {
        self.restarts += 1;
        let mut newly_circular = Vec::new();
        for anchor in fed {
            self.mark(*anchor, &mut newly_circular);
        }
    }

    /// Marks an anchor circular. A marked anchor neither writes nor reads:
    /// its facts are spent.
    fn mark(&mut self, cell: CellReferenceIndex, newly_circular: &mut Vec<CellReferenceIndex>) {
        if self.circular.contains(&key(cell)) {
            return;
        }
        self.circular.push(key(cell));
        newly_circular.push(cell);
        self.facts.retain(|(a, r)| *a != cell && *r != cell);
    }

    /// Everything reachable from `start` along the facts, `start` included,
    /// with `edge` giving the direction to follow.
    fn reachable(
        &self,
        start: CellReferenceIndex,
        edge: fn(
            CellReferenceIndex,
            CellReferenceIndex,
        ) -> (CellReferenceIndex, CellReferenceIndex),
    ) -> Vec<CellReferenceIndex> {
        let mut seen = vec![start];
        let mut todo = vec![start];
        while let Some(cell) = todo.pop() {
            for (a, r) in &self.facts {
                let (from, to) = edge(*a, *r);
                if from == cell && !seen.contains(&to) {
                    seen.push(to);
                    todo.push(to);
                }
            }
        }
        seen
    }
}

/// A defined name whose formula is being evaluated. A name stands for its
/// formula inside the formula that uses it, evaluated for that formula's
/// cell, whose relative references it follows. The same name evaluated for
/// another cell is another step of the path, as another cell would be.
/// `cells_below` is how many cells `Evaluation::stack` held when it started:
/// the cells above that are waiting for it.
pub(crate) struct RunningName {
    pub(crate) scope: Option<u32>,
    pub(crate) name: String,
    pub(crate) cell: CellKey,
    pub(crate) cells_below: usize,
}

impl RunningName {
    /// Whether `other` evaluates the same name for the same cell: then the
    /// name's formula uses itself, and the path is a loop.
    pub(crate) fn repeats(&self, other: &RunningName) -> bool {
        self.cell == other.cell && self.scope == other.scope && self.name == other.name
    }
}

/// Everything the evaluation needs besides the workbook itself.
pub(crate) struct Evaluation {
    /// The dynamic anchors, in the order in which they are evaluated. A full
    /// evaluation starts from natural `(sheet, row, column)` order, and the
    /// order its restarts arrive at stays for the evaluations of changed
    /// cells that follow, with new anchors appended in natural order.
    pub(crate) anchor_order: Vec<CellReferenceIndex>,
    /// Whether the last full pass blocked an array with the spill of another
    /// (`Model::contests_a_cell`).
    pub(crate) contested: bool,
    /// In an evaluation of changed cells, whether the root running now read
    /// another formula or a spill cell (`Model::new_array_takes_a_turn`).
    pub(crate) read_another_turn: bool,
    /// The arrays the last full evaluation listed, at their places now.
    pub(crate) fully_listed: HashSet<CellKey, KeyBuild>,
    /// In an evaluation of changed cells, the arrays the last full
    /// evaluation ran ahead of an array that comes before them in the sheet
    /// (`Model::out_of_sheet_order`).
    pub(crate) ran_ahead: HashSet<CellKey, KeyBuild>,
    /// In an evaluation of changed cells, the arrays the last full
    /// evaluation ran behind an array that comes after them in the sheet.
    pub(crate) ran_behind: HashSet<CellKey, KeyBuild>,
    /// The defined names whose formulas are being evaluated, innermost
    /// last, each with the cell it is evaluated for and its place among the
    /// cells of `stack` (`Model::defined_formula`).
    pub(crate) names_running: Vec<RunningName>,
    /// The arrays formulas share within the pass (`crate::shared_work`).
    pub(crate) shared: crate::shared_work::SharedWork,
    /// In an evaluation of changed cells, the place of each anchor in
    /// `anchor_order`.
    pub(crate) anchor_ranks: HashMap<CellKey, usize, KeyBuild>,
    /// In an evaluation of changed cells, what each formula that ran again
    /// read the time before.
    pub(crate) read_before: HashMap<CellKey, Reads, KeyBuild>,
    /// The array whose turn each formula ran in during the last full pass,
    /// the root of the recursion that first reached it. A formula no array
    /// reached ran in a turn of its own and is not here.
    pub(crate) reached_by: HashMap<CellKey, CellKey, KeyBuild>,
    /// Formula cells touched in the current pass, and their state.
    pub(crate) cells: HashMap<CellKey, CellState, KeyBuild>,
    /// Cells being evaluated, innermost last.
    pub(crate) stack: Vec<CellReferenceIndex>,
    /// The cell the driver is evaluating: the root of the current recursion,
    /// on whose behalf every read of the pass is recorded.
    pub(crate) root: Option<CellReferenceIndex>,
    /// Cells known to be circular. Marked on the stack when a read closes a
    /// loop, when an anchor's spill feeds its own inputs
    /// (`Model::spill_feeds_its_anchor`), or by the driver when anchors read
    /// each other's areas; the latter survive restarts within one evaluation.
    pub(crate) circular: HashSet<CellKey, KeyBuild>,
    /// The anchors the driver marked circular before the pass started
    /// (`RestartLog`). Only these are not run at all: a cell found on a loop
    /// during the pass was running when it was found, and runs to its end,
    /// as it does when the recursion unwinds and replays it, so the cells it
    /// reads after that are evaluated in the same place whatever the depth.
    pub(crate) known_circular: HashSet<CellKey, KeyBuild>,
    /// Formulas whose evaluation met a loop in the current pass: every cell
    /// on the stack when a loop was found, the formulas waiting for the ones
    /// on it included. The stack holds the same cells whether or not the
    /// recursion unwound on the way, so this is the same at every depth,
    /// while the moment the loop is found is not. Shared work that read one
    /// of them is not kept (`Model::shared_array_value`).
    pub(crate) met_loop: HashSet<CellKey, KeyBuild>,
    /// What formulas saw at the positions they read in the current pass, and
    /// the root of the recursion the read was made in (the cell the driver was
    /// evaluating at the time), one record per kind.
    pub(crate) seen: HashMap<CellKey, SeenRecord, KeyBuild>,
    /// Rectangles read as empty in one go, with their root (`SeenRange`).
    pub(crate) seen_ranges: Vec<SeenRange>,
    /// The used area of each sheet a whole column or row was clipped to in the
    /// current pass, as its last row and last column (`Model::used_area`).
    /// Finding it walks every cell of the sheet, so it is found once a pass,
    /// and kept up to date as the pass writes cells (`note_cells_written`).
    pub(crate) used_areas: HashMap<u32, (i32, i32)>,
    /// The vectors lookup functions read in the current pass, by range, so
    /// that lookups over the same range share one read (`Model::shared_array`).
    pub(crate) lookup_vectors: HashMap<LookupKey, Arc<SearchValues>>,
    /// How many cells `lookup_vectors` holds, kept below
    /// `MAX_LOOKUP_VECTOR_CELLS`.
    pub(crate) lookup_vector_cells: usize,
    /// Number of vectors lookups read from the sheet in the last pass, rather
    /// than shared. For tests and tuning.
    pub(crate) lookup_vectors_read: u32,
    /// Set when the current pass must be abandoned. Every evaluation in
    /// progress then returns without storing anything.
    pub(crate) restart: Option<Restart>,
    /// Which formula read what (`Dependencies`).
    pub(crate) dependencies: Dependencies,
    /// In an evaluation of changed cells, the formulas that run again. Any
    /// other formula keeps the value it has.
    pub(crate) only: Option<HashSet<CellKey, KeyBuild>>,
    /// In an evaluation of changed cells, formulas found to depend on cells
    /// an array spilled into or gave up during the pass, which were not known
    /// to run when it started. They run once the roots have.
    pub(crate) pending: Vec<CellReferenceIndex>,
    /// In an evaluation of changed cells, every cell an array wrote or
    /// cleared: they are among the cells the evaluation changed. If the pass
    /// is abandoned nothing is put back, since the full evaluation that
    /// follows starts from the inputs alone (`Model::start_from_inputs`).
    pub(crate) array_writes: Vec<CellKey>,
    /// Cells changed since the last evaluation that the next evaluation of
    /// changed cells is not told about: those undo and redo wrote, and the
    /// formulas a structural edit found need to run again. Kept only while
    /// the record of reads is complete; a full evaluation clears it.
    pub(crate) journal: HashSet<CellKey, KeyBuild>,
    /// Set by a structural edit that kept the record of reads, until the
    /// next evaluation: only then may an evaluation of changed cells cut over
    /// to evaluating everything (`MOST_TO_RUN_AGAIN_ALWAYS`).
    pub(crate) cells_moved: bool,
    /// The records of sheets deleted since cells or sheets last moved
    /// (`KeptSheet`).
    pub(crate) kept_sheets: Vec<KeptSheet>,
    /// How many formulas the last full pass ran, those that read nothing
    /// included.
    pub(crate) formulas_in_last_pass: usize,
    /// True while `evaluate()` is running a pass. Outside a pass (conditional
    /// formatting at load time, formula helpers) there is no driver to restart
    /// anything, so cells are simply evaluated on demand.
    pub(crate) in_pass: bool,
    /// Number of restarts the last `evaluate()` needed. For tests and tuning.
    pub(crate) restarts_in_last_evaluation: u32,
    /// Number of formulas running right now, that is the depth of the
    /// recursion. It can be smaller than `stack.len()`: see `unwinding`.
    pub(crate) depth: usize,
    /// The deepest the recursion is allowed to go, in formulas.
    pub(crate) max_depth: usize,
    /// The most stack the recursion is allowed to use, in bytes, measured from
    /// the outermost formula. How much one formula needs varies a lot, with
    /// the formula and with the build, so a number of formulas alone does not
    /// bound the stack.
    pub(crate) max_stack: usize,
    /// Where the stack was when the outermost formula started.
    pub(crate) stack_base: usize,
    /// Set when the recursion got too deep. Like a pending restart, every
    /// evaluation in progress then returns without storing anything; unlike a
    /// restart, the cells stay on `stack`, still `Evaluating`, to be run again
    /// from the top once the recursion has unwound.
    pub(crate) unwinding: bool,
}

/// How deep the recursion may go when nobody has said otherwise, in formulas
/// and in bytes of stack. Measured on a chain of `=A2+1`: a formula takes about
/// 3 KB of stack in a release build and 16 KB in a debug build, and three to
/// four times that when it nests a few functions. The limits are far below
/// what the smallest common stacks hold (1 MB in WebAssembly, 2 MB for a
/// thread) and cost nothing to workbooks that never reach them.
const DEFAULT_MAX_DEPTH: usize = 64;

/// The most cells the lookup vectors of one pass may hold together. Lookups
/// over the same few ranges stay well below it. Many ranges that each differ
/// a little (a relative range copied down a column) would otherwise keep a
/// copy of nearly the same cells for every formula; past the limit a vector is
/// read and not kept, as it would be with no sharing at all.
const MAX_LOOKUP_VECTOR_CELLS: usize = 1 << 20;

/// The cells a lookup vector was read from, as given to `prepare_array`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LookupKey {
    pub(crate) sheet: u32,
    pub(crate) row1: i32,
    pub(crate) column1: i32,
    pub(crate) row2: i32,
    pub(crate) column2: i32,
    pub(crate) is_row_vector: bool,
}
const DEFAULT_MAX_STACK: usize = 256 * 1024;

/// Roughly where the stack is: the address of a local.
#[inline(never)]
fn stack_address() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// The limit a new model starts with. Under test it can be set from outside,
/// `IRONCALC_MAX_DEPTH=1 cargo test`, so that every test of the crate runs
/// through the unwind and the replay.
fn default_max_depth() -> usize {
    #[cfg(test)]
    if let Some(max_depth) = std::env::var("IRONCALC_MAX_DEPTH")
        .ok()
        .and_then(|value| value.parse().ok())
    {
        return max_depth;
    }
    DEFAULT_MAX_DEPTH
}

/// What a model's evaluation is told from outside: how deep it may recurse
/// and what formulas may share. It is the only part of `Evaluation` a full
/// evaluation keeps (`Evaluation::from_settings`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct EvaluationSettings {
    pub(crate) max_depth: usize,
    pub(crate) max_stack: usize,
    pub(crate) fewest_shared_cells: Option<i64>,
    pub(crate) most_shared_bytes: usize,
    #[cfg(test)]
    pub(crate) shared_watched: bool,
}

impl Default for EvaluationSettings {
    fn default() -> Self {
        let shared = crate::shared_work::SharedWork::default();
        EvaluationSettings {
            max_depth: default_max_depth(),
            max_stack: DEFAULT_MAX_STACK,
            fewest_shared_cells: shared.fewest_cells,
            most_shared_bytes: shared.most_bytes,
            #[cfg(test)]
            shared_watched: false,
        }
    }
}

impl Default for Evaluation {
    fn default() -> Self {
        Evaluation::from_settings(EvaluationSettings::default())
    }
}

impl Evaluation {
    /// The settings this evaluation was told (`EvaluationSettings`).
    pub(crate) fn settings(&self) -> EvaluationSettings {
        EvaluationSettings {
            max_depth: self.max_depth,
            max_stack: self.max_stack,
            fewest_shared_cells: self.shared.fewest_cells,
            most_shared_bytes: self.shared.most_bytes,
            #[cfg(test)]
            shared_watched: self.shared.watched,
        }
    }

    /// An evaluation that knows nothing but `settings`: no order, no record
    /// of reads, no loop, no shared work, no journal. A full evaluation
    /// starts from one (`Model::start_from_inputs`).
    pub(crate) fn from_settings(settings: EvaluationSettings) -> Self {
        Evaluation {
            anchor_order: Vec::new(),
            contested: false,
            read_another_turn: false,
            fully_listed: HashSet::default(),
            ran_ahead: HashSet::default(),
            ran_behind: HashSet::default(),
            names_running: Vec::new(),
            shared: crate::shared_work::SharedWork::with_settings(&settings),
            anchor_ranks: HashMap::default(),
            read_before: HashMap::default(),
            reached_by: HashMap::default(),
            cells: HashMap::default(),
            stack: Vec::new(),
            root: None,
            circular: HashSet::default(),
            known_circular: HashSet::default(),
            met_loop: HashSet::default(),
            seen: HashMap::default(),
            seen_ranges: Vec::new(),
            used_areas: HashMap::new(),
            lookup_vectors: HashMap::new(),
            lookup_vector_cells: 0,
            lookup_vectors_read: 0,
            restart: None,
            dependencies: Dependencies::default(),
            only: None,
            pending: Vec::new(),
            array_writes: Vec::new(),
            journal: HashSet::default(),
            cells_moved: false,
            kept_sheets: Vec::new(),
            formulas_in_last_pass: 0,
            in_pass: false,
            restarts_in_last_evaluation: 0,
            depth: 0,
            max_depth: settings.max_depth,
            max_stack: settings.max_stack,
            stack_base: 0,
            unwinding: false,
        }
    }

    /// Whether the pass is being abandoned or the recursion is unwinding:
    /// nothing computed now is a value, and nothing read now is a read.
    pub(crate) fn abandoning(&self) -> bool {
        self.restart.is_some() || self.unwinding
    }
    /// See `Model::record_seen`. Here so that a read can be put on record
    /// while the sheet it was made in is still borrowed.
    /// Keeps a lookup vector read in this pass for the next lookup over the
    /// same range, unless that would take the vectors kept past
    /// `MAX_LOOKUP_VECTOR_CELLS`.
    pub(crate) fn keep_lookup_vector(&mut self, key: LookupKey, values: &Arc<SearchValues>) {
        if self.lookup_vector_cells + values.len() > MAX_LOOKUP_VECTOR_CELLS {
            return;
        }
        self.lookup_vector_cells += values.len();
        self.lookup_vectors.insert(key, values.clone());
    }

    pub(crate) fn record_seen(&mut self, position: CellReferenceIndex, seen: Seen) {
        if !self.in_pass || self.abandoning() {
            return;
        }
        if let Some(root) = self.root {
            let record = self.seen.entry(key(position)).or_default();
            let slot = match seen {
                Seen::Empty => &mut record.empty,
                Seen::Occupied => &mut record.occupied,
            };
            if slot.is_none() {
                *slot = Some(root);
            }
        }
    }
}

impl<'a> Model<'a> {
    /// What the record holds about the sheet at `index`, about to be deleted
    /// as the sheet whose `sheet_id` is given, and the anchor order: none
    /// while the record is incomplete. Push it with `keep_sheet` once the
    /// delete has moved the record.
    pub(crate) fn sheet_record(&self, index: u32, sheet_id: u32) -> Option<KeptSheet> {
        let evaluation = &self.evaluation;
        evaluation.dependencies.complete.then(|| KeptSheet {
            sheet_id,
            index,
            record: evaluation
                .dependencies
                .of_sheet(index, &evaluation.reached_by),
            anchor_order: evaluation.anchor_order.clone(),
            changed: HashSet::default(),
        })
    }

    /// Keeps the record of a deleted sheet for its undo (`KeptSheet`), in
    /// place of any record kept for an earlier sheet with the same
    /// `sheet_id`. A new sheet can take the id of a deleted one, so that
    /// record could be taken for the wrong sheet; with none kept, undoing
    /// the earlier delete runs every formula of its sheet again.
    pub(crate) fn keep_sheet(&mut self, sheet_id: u32, kept: Option<KeptSheet>) {
        self.forget_kept_sheet(sheet_id);
        if let Some(kept) = kept.filter(|_| self.evaluation.dependencies.complete) {
            self.evaluation.kept_sheets.push(kept);
        }
    }

    /// Drops the kept record of a deleted sheet whose `sheet_id` is given.
    /// Undoing the add of a sheet deletes it, and no undo puts that sheet
    /// back through its record (`KeptSheet`).
    pub(crate) fn forget_kept_sheet(&mut self, sheet_id: u32) {
        self.evaluation
            .kept_sheets
            .retain(|kept| kept.sheet_id != sheet_id);
    }

    /// Takes the kept record of the deleted sheet `sheet_id`, if it still
    /// holds, before the sheet is put back at `index`.
    pub(crate) fn take_kept_sheet(&mut self, sheet_id: u32, index: u32) -> Option<KeptSheet> {
        let kept = &mut self.evaluation.kept_sheets;
        let at = kept
            .iter()
            .position(|sheet| sheet.sheet_id == sheet_id && sheet.index == index)?;
        Some(kept.swap_remove(at))
    }

    /// Puts back the record of a sheet the undo of its delete put back at
    /// `kept.index`, with the anchor order from before the delete when the
    /// order has not changed since, and returns the formulas of the sheet
    /// that have to run again: those that read a cell changed since. A
    /// formula with nothing on record read nothing, since the record was
    /// complete; a volatile one runs in every evaluation of changed cells.
    pub(crate) fn put_back_sheet(&mut self, kept: KeptSheet, formulas: &[CellKey]) -> Vec<CellKey> {
        let KeptSheet {
            index,
            record,
            anchor_order,
            changed,
            ..
        } = kept;
        let evaluation = &mut self.evaluation;
        if !evaluation.dependencies.complete {
            return formulas.to_vec();
        }
        let stale: Vec<CellKey> = formulas
            .iter()
            .filter(|(_, row, column)| {
                record
                    .reads
                    .get(&(*row, *column))
                    .is_some_and(|reads| reads.meet(&changed))
            })
            .copied()
            .collect();
        evaluation.dependencies.put_back(index, &record);
        evaluation.reached_by.extend(record.reached_by);
        let others: Vec<CellReferenceIndex> = anchor_order
            .iter()
            .filter(|anchor| anchor.sheet != index)
            .copied()
            .collect();
        if others == evaluation.anchor_order {
            evaluation.anchor_order = anchor_order;
        }
        stale
    }

    /// Puts `cell` on the journal of cells the next evaluation of changed
    /// cells runs from, as if its caller had listed it. Nothing is kept while
    /// the record of reads is incomplete: that evaluation is a full one.
    pub(crate) fn note_changed(&mut self, cell: CellReferenceIndex) {
        if self.evaluation.dependencies.complete {
            self.evaluation.journal.insert(key(cell));
        }
    }

    /// Moves what the evaluation knows about positions with the cells a
    /// shift moved: the record of reads, the anchor order, the turns of the
    /// last full pass and the journal. `dirty` are formulas, at their place
    /// after the shift, that have to run again; the record adds those whose
    /// reads hold other cells now.
    pub(crate) fn displace_evaluation(
        &mut self,
        shift: &impl Displacement,
        mut dirty: Vec<CellKey>,
    ) {
        let evaluation = &mut self.evaluation;
        evaluation.kept_sheets.clear();
        if !evaluation.dependencies.complete {
            evaluation.journal.clear();
            return;
        }
        evaluation.cells_moved = true;
        evaluation.dependencies.displace(shift, &mut dirty);
        let at = |cell: CellReferenceIndex| {
            shift
                .place(key(cell))
                .map(|(sheet, row, column)| CellReferenceIndex { sheet, row, column })
        };
        evaluation.anchor_order = evaluation
            .anchor_order
            .iter()
            .filter_map(|anchor| at(*anchor))
            .collect();
        evaluation.fully_listed = std::mem::take(&mut evaluation.fully_listed)
            .into_iter()
            .filter_map(|anchor| shift.place(anchor))
            .collect();
        evaluation.reached_by = std::mem::take(&mut evaluation.reached_by)
            .into_iter()
            .filter_map(|(formula, root)| Some((shift.place(formula)?, shift.place(root)?)))
            .collect();
        evaluation.circular = std::mem::take(&mut evaluation.circular)
            .into_iter()
            .filter_map(|cell| shift.place(cell))
            .collect();
        evaluation.anchor_ranks.clear();
        evaluation.read_before.clear();
        evaluation.journal = std::mem::take(&mut evaluation.journal)
            .into_iter()
            .filter_map(|cell| shift.place(cell))
            .chain(dirty)
            .collect();
    }

    /// Puts the model where only its inputs say anything: the formulas,
    /// values, defined names and sheets. Everything an evaluation computes
    /// and a later one could read is dropped: the evaluation state goes back
    /// to its settings alone (`Evaluation::from_settings`), every formula's
    /// value is unevaluated, every dynamic anchor holds no area, and the
    /// cells dynamic arrays spilled into, and spill cells whose array is
    /// gone, are empty again. A CSE array keeps its area, which is an input,
    /// and its cells, which its anchor writes before anyone reads them. LET
    /// variables, LAMBDAs and links go too. Every sheet is walked: a sheet
    /// without formulas can still hold spill cells a saved file left, whose
    /// array is gone. A full evaluation starts here, so it is a function of
    /// the inputs and of nothing an earlier evaluation left.
    pub(crate) fn start_from_inputs(&mut self) {
        self.evaluation = Evaluation::from_settings(self.evaluation.settings());
        self.clear_variable_stack();
        self.clear_lambdas();
        self.links.clear();
        self.cf_cache.clear();
        for sheet in 0..self.workbook.worksheets.len() as u32 {
            let Ok(worksheet) = self.workbook.worksheet_mut(sheet) else {
                continue;
            };
            let mut computed: Vec<(i32, i32)> = Vec::new();
            let mut spilled: Vec<(i32, i32, (i32, i32))> = Vec::new();
            for (row, column, cell) in worksheet.sheet_data.cells() {
                match &*cell {
                    Cell::CellFormula { .. } | Cell::ArrayFormula { .. } => {
                        computed.push((row, column))
                    }
                    Cell::SpillCell { a, .. } => spilled.push((row, column, *a)),
                    _ => {}
                }
            }
            let empty: Vec<(i32, i32)> = spilled
                .into_iter()
                .filter(|(_, _, (anchor_row, anchor_column))| {
                    !matches!(
                        worksheet.cell(*anchor_row, *anchor_column).as_deref(),
                        Some(Cell::ArrayFormula {
                            kind: ArrayKind::Cse,
                            ..
                        })
                    )
                })
                .map(|(row, column, _)| (row, column))
                .collect();
            for (row, column) in computed {
                match worksheet.cell_mut(row, column).as_deref_mut() {
                    Some(Cell::CellFormula { v, .. }) => *v = FormulaValue::Unevaluated,
                    Some(Cell::ArrayFormula { r, kind, v, .. }) => {
                        if matches!(kind, ArrayKind::Dynamic) {
                            *r = (1, 1);
                        }
                        *v = FormulaValue::Unevaluated;
                    }
                    _ => {}
                }
            }
            for (row, column) in empty {
                let _ = worksheet.cell_clear_contents(row, column);
            }
        }
    }

    /// Evaluates every formula in the workbook.
    ///
    /// It starts from the inputs alone (`start_from_inputs`), so every
    /// evaluation starts from the same sheet: the formulas and values, with
    /// no array holding any cell. Then passes run from natural
    /// `(sheet, row, column)` order until one completes without a restart.
    /// `RestartLog` learns from each restart, reorders the anchors and marks
    /// what it proves circular; see there for why the loop ends. A marked
    /// anchor stores `#CIRC!` and keeps no spill cells.
    ///
    /// The arrays run first. A formula typed since the last evaluation is
    /// not known as one until it has run and returned an array, so when a
    /// run finds arrays the list did not hold, the evaluation runs again with
    /// them in it, from the same sheet, as a model loaded from the workbook
    /// would list them. The list only grows within an evaluation, so this
    /// ends.
    ///
    /// Which array gets a cell two of them want, and which cells of a loop
    /// store `#CIRC!`, depend on the order the arrays run in. Starting from
    /// the same sheet and the same order makes both a function of the
    /// workbook's formulas and values alone, whatever an earlier evaluation
    /// left or learned, and evaluating it again gives the same values. The
    /// order an earlier evaluation learned would save its restarts, but a
    /// loop found from natural order need not be found from it.
    pub fn evaluate(&mut self) {
        self.start_from_inputs();
        let mut listed = self.dynamic_anchors_in_natural_order();
        let mut restarts = 0;
        loop {
            let anchors: Vec<(CellReferenceIndex, Cell)> = self
                .dynamic_spills()
                .into_iter()
                .filter(|(_, cell)| matches!(cell, Cell::ArrayFormula { .. }))
                .collect();
            self.restore_dynamic_spills(&anchors);
            self.evaluation.anchor_order = listed.clone();
            let mut log = RestartLog::new();
            loop {
                while let Some(restart) = self.run_pass(&log.circular) {
                    log.record(&restart, &mut self.evaluation.anchor_order);
                    self.restore_dynamic_spills(&anchors);
                }
                let fed = self.arrays_fed_by_their_spills();
                if fed.is_empty() {
                    break;
                }
                log.mark_fed(&fed);
                self.restore_dynamic_spills(&anchors);
            }
            restarts += log.restarts;
            let mut grown: Vec<CellReferenceIndex> = self
                .dynamic_anchors_in_natural_order()
                .into_iter()
                .chain(listed.iter().copied())
                .collect();
            grown.sort_by_key(|cell| key(*cell));
            grown.dedup();
            if grown == listed {
                break;
            }
            listed = grown;
        }
        self.evaluation.fully_listed = self
            .evaluation
            .anchor_order
            .iter()
            .map(|anchor| key(*anchor))
            .collect();
        self.evaluation.journal.clear();
        self.evaluation.kept_sheets.clear();
        self.evaluation.cells_moved = false;
        self.evaluation.restarts_in_last_evaluation = restarts;
        self.evaluation.dependencies.complete =
            self.evaluation.circular.is_empty() && !self.evaluation.contested;
        self.evaluate_conditional_formatting();
    }

    pub fn refresh_conditional_formatting(&mut self) {
        self.evaluation.only = Some(HashSet::default());
        self.evaluate_conditional_formatting();
        self.evaluation.only = None;
    }

    /// Evaluates the formulas that depend on `changed`, cells whose content
    /// was set or cleared since the last evaluation, and leaves every other
    /// formula as it is. The result is the one `evaluate` gives.
    ///
    /// Returns the cells whose content the evaluation may have changed: the
    /// formulas that ran again and the cells their arrays wrote or cleared.
    /// Returns `None` when the whole workbook was evaluated instead: when no
    /// full evaluation has recorded what each formula reads since cells last
    /// moved, or when the pass met something only a full evaluation decides
    /// (`Restart`).
    ///
    /// Arrays run in the order the last full evaluation kept for them
    /// (`anchor_order`), with arrays added since appended in natural order,
    /// before every other formula, as they do there. An array whose spill
    /// grows or shrinks changes cells nobody marked: the formulas that read
    /// them join the pass, or, when one that already ran may have read them,
    /// the whole workbook is evaluated. So it is when an array finds a cell it
    /// wants held by another array (`Model::contests_a_cell`): which of two
    /// arrays gets a cell is decided by a full evaluation, from natural order,
    /// as a model loaded from the workbook decides it.
    pub fn evaluate_changed(
        &mut self,
        changed: &[CellReferenceIndex],
    ) -> Option<Vec<CellReferenceIndex>> {
        let mut listed: HashSet<CellKey, KeyBuild> =
            changed.iter().map(|cell| key(*cell)).collect();
        let mut journal: Vec<CellKey> = std::mem::take(&mut self.evaluation.journal)
            .into_iter()
            .filter(|cell| listed.insert(*cell))
            .collect();
        journal.sort_unstable();
        let changed: Vec<CellReferenceIndex> = changed
            .iter()
            .copied()
            .chain(
                journal
                    .into_iter()
                    .map(|(sheet, row, column)| CellReferenceIndex { sheet, row, column }),
            )
            .collect();
        let changed = changed.as_slice();
        let cells_moved = std::mem::take(&mut self.evaluation.cells_moved);
        let natural = self.dynamic_anchors_in_natural_order();
        self.sync_anchor_order(&natural);
        if !self.evaluation.dependencies.complete {
            self.evaluate();
            return None;
        }
        let (ahead, behind) = self.out_of_sheet_order(&natural);
        let mut seeds: Vec<Area> = Vec::new();
        let mut was_an_array: Vec<CellKey> = Vec::new();
        self.evaluation.read_before.clear();
        for cell in changed {
            seeds.push(Area::cell(key(*cell)));
            if let Some(output) = self.evaluation.dependencies.outputs.remove(&key(*cell)) {
                seeds.push(output);
                was_an_array.push(key(*cell));
            }
            if let Some(before) = self.evaluation.dependencies.forget(key(*cell)) {
                self.evaluation.read_before.insert(key(*cell), before);
            }
        }
        let volatile = self.volatile_formulas();
        seeds.extend(volatile.iter().map(|cell| Area::cell(*cell)));
        let mut again = self.evaluation.dependencies.dependents(seeds, None);
        again.extend(changed.iter().map(|cell| key(*cell)));
        again.extend(volatile);
        let to_run = again
            .iter()
            .filter(|cell| {
                !listed.contains(*cell) || self.evaluation.read_before.contains_key(*cell)
            })
            .count();
        if cells_moved
            && to_run >= MOST_TO_RUN_AGAIN_ALWAYS
            && to_run * 2 > self.evaluation.formulas_in_last_pass
        {
            self.evaluate();
            return None;
        }
        self.evaluation.anchor_ranks = self
            .evaluation
            .anchor_order
            .iter()
            .enumerate()
            .map(|(position, anchor)| (key(*anchor), position))
            .collect();
        if again.iter().any(|cell| behind.contains(cell)) {
            self.evaluate();
            return None;
        }
        self.evaluation.ran_ahead = ahead;
        self.evaluation.ran_behind = behind;
        let mut gone: Vec<(CellKey, bool)> = Vec::new();
        for cell in changed {
            let still = self
                .fetch_cell(*cell)
                .as_deref()
                .and_then(FormulaCell::of)
                .is_some();
            if !still && self.evaluation.read_before.contains_key(&key(*cell)) {
                gone.push((key(*cell), was_an_array.contains(&key(*cell))));
            }
        }
        for (formula, was) in gone {
            if self.reads_gone_with(formula, was) {
                self.evaluate();
                return None;
            }
        }
        let mut anchors: Vec<CellReferenceIndex> = Vec::new();
        let mut formulas: Vec<CellReferenceIndex> = Vec::new();
        for (sheet, row, column) in &again {
            let cell = CellReferenceIndex {
                sheet: *sheet,
                row: *row,
                column: *column,
            };
            match self.fetch_cell(cell).as_deref().and_then(FormulaCell::of) {
                Some(FormulaCell {
                    array: Some((true, _)),
                    ..
                }) => anchors.push(cell),
                Some(_) => formulas.push(cell),
                None => {}
            }
        }
        let ranks = &self.evaluation.anchor_ranks;
        anchors.sort_by_key(|cell| {
            (
                ranks.get(&key(*cell)).copied().unwrap_or(usize::MAX),
                key(*cell),
            )
        });
        formulas.sort_by_key(|cell| key(*cell));
        let roots: Vec<CellReferenceIndex> = anchors.into_iter().chain(formulas).collect();
        self.evaluation.array_writes.clear();
        if self.run_pass_over(roots, Some(again)).is_some() {
            self.evaluate();
            return None;
        }
        if self.spills_feed_anchors() {
            self.evaluate();
            return None;
        }
        let mut touched: Vec<CellKey> = self.evaluation.cells.keys().copied().collect();
        touched.extend(std::mem::take(&mut self.evaluation.array_writes));
        touched.sort_unstable();
        touched.dedup();
        for kept in &mut self.evaluation.kept_sheets {
            let index = kept.index;
            let before =
                |(sheet, row, column): CellKey| (sheet + u32::from(sheet >= index), row, column);
            kept.changed
                .extend(changed.iter().map(|cell| before(key(*cell))));
            kept.changed
                .extend(touched.iter().map(|cell| before(*cell)));
        }
        // Every formula is current now: those that depended on the changes
        // ran again, the others kept their values. Conditional formatting
        // reads them as they are instead of evaluating them on demand.
        self.evaluation.only = Some(HashSet::default());
        self.evaluate_conditional_formatting();
        self.evaluation.only = None;
        Some(
            touched
                .into_iter()
                .map(|(sheet, row, column)| CellReferenceIndex { sheet, row, column })
                .collect(),
        )
    }

    /// After an evaluation of changed cells ran every formula it had to,
    /// whether an array that ran reads a cell of its own spill, directly or
    /// through other formulas, by the record of reads: a loop a full
    /// evaluation finds when the array commits (`spill_feeds_its_anchor`).
    /// Now the record is whole again: the formulas that ran hold what they
    /// read now, the others what they read in the last full evaluation,
    /// which is what they would read again. An array that did not run reads
    /// nothing that changed, and a loop the edit made goes through a formula
    /// that changed, which every array on it reads.
    fn spills_feed_anchors(&self) -> bool {
        self.evaluation
            .cells
            .keys()
            .any(|anchor| self.fed_by_its_spill(*anchor))
    }

    /// Whether the array at `anchor` read a cell of the spill it holds,
    /// directly or through other formulas, by the record of reads.
    fn fed_by_its_spill(&self, anchor: CellKey) -> bool {
        let dependencies = &self.evaluation.dependencies;
        let Some(output) = dependencies.output(anchor) else {
            return false;
        };
        let spill = spill_rectangles(anchor, output.row2, output.column2);
        !spill.is_empty() && dependencies.reaches(spill, anchor)
    }

    /// After a full pass that ran every formula, the dynamic arrays whose
    /// spill they read, directly or through other formulas, by the record of
    /// reads, in sheet order. An array checks its spill when it commits
    /// (`spill_feeds_its_anchor`), and the formulas that have not run yet by
    /// then have no record: `=INDEX(A2:B5,1)` in B3 spills into C3 before
    /// `=COUNTBLANK(C:C)` in B5 has run, and whether B3 was found on a loop
    /// depended on whether another formula that reads column C ran first.
    /// Now the record is whole, so the verdict depends on the references
    /// alone. The evaluation marks them circular and runs again.
    fn arrays_fed_by_their_spills(&self) -> Vec<CellReferenceIndex> {
        let mut fed: Vec<CellKey> = self
            .evaluation
            .dependencies
            .outputs
            .keys()
            .copied()
            .filter(|anchor| {
                let (sheet, row, column) = *anchor;
                matches!(
                    self.fetch_cell(CellReferenceIndex { sheet, row, column })
                        .as_deref(),
                    Some(Cell::ArrayFormula {
                        kind: ArrayKind::Dynamic,
                        ..
                    })
                ) && self.fed_by_its_spill(*anchor)
            })
            .collect();
        fed.sort_unstable();
        fed.into_iter()
            .map(|(sheet, row, column)| CellReferenceIndex { sheet, row, column })
            .collect()
    }

    /// The pairs of arrays whose order the last full evaluation learned from
    /// the cells they occupy: `ahead`, each array it ran ahead of an array
    /// that comes before it in the sheet, `natural`, and that reads its
    /// spill or the cells its array needs, directly or through other
    /// formulas; and `behind`, each such reader. A full evaluation starts in
    /// sheet order and runs a later array ahead of an earlier one when the
    /// earlier one's turn read a cell the later one then spilled into. The
    /// earlier array read that cell empty first, so what it wants then, and
    /// whether that leaves the later array room to spill, decide whether the
    /// order changes again: the spill feeds back through the cells the
    /// arrays occupy. An evaluation of changed cells keeps the order, so it
    /// hands over to a full evaluation when an array `behind` runs again
    /// (`evaluate_changed`, `follow_spill`) or the spill of an array `ahead`
    /// changes (`follow_spill`). Arrays new since the last full evaluation
    /// are left to `new_array_takes_a_turn`. The pairs are found before the
    /// edit's own cells lose their record: an array typed over one of a pair
    /// still has the reads and the area the full evaluation learned the
    /// order from.
    fn out_of_sheet_order(
        &self,
        natural: &[CellReferenceIndex],
    ) -> (HashSet<CellKey, KeyBuild>, HashSet<CellKey, KeyBuild>) {
        let place: HashMap<CellKey, usize, KeyBuild> = natural
            .iter()
            .enumerate()
            .map(|(place, anchor)| (key(*anchor), place))
            .collect();
        let kept: Vec<(CellKey, usize)> = self
            .evaluation
            .anchor_order
            .iter()
            .map(|anchor| key(*anchor))
            .filter(|anchor| self.evaluation.fully_listed.contains(anchor))
            .filter_map(|anchor| Some((anchor, *place.get(&anchor)?)))
            .collect();
        let mut earliest_after = vec![usize::MAX; kept.len() + 1];
        for (rank, (_, place)) in kept.iter().enumerate().rev() {
            earliest_after[rank] = earliest_after[rank + 1].min(*place);
        }
        let mut ahead = HashSet::default();
        let mut behind = HashSet::default();
        for (rank, (later, later_place)) in kept.iter().enumerate() {
            if earliest_after[rank + 1] >= *later_place {
                continue;
            }
            let Some(output) = self.evaluation.dependencies.output(*later) else {
                continue;
            };
            let readers = self
                .evaluation
                .dependencies
                .dependents([output], Some(*later));
            for (earlier, earlier_place) in &kept[rank + 1..] {
                if earlier_place < later_place && readers.contains(earlier) {
                    behind.insert(*earlier);
                    ahead.insert(*later);
                }
            }
        }
        (ahead, behind)
    }

    /// In an evaluation of changed cells, notes a cell an array writes or
    /// clears (`array_writes`).
    pub(crate) fn note_array_write(&mut self, sheet: u32, row: i32, column: i32) {
        if self.evaluation.only.is_none() || !self.evaluation.in_pass {
            return;
        }
        self.evaluation.array_writes.push((sheet, row, column));
    }

    /// Abandons the pass on behalf of the dynamic anchor at `anchor`, which
    /// finds the spill cells `cells` of other dynamic arrays in the area it
    /// wants, when the pass cannot decide who gets them (`Restart::Contest`).
    /// A full evaluation starts with no array holding any cell, so a cell is
    /// held by an array that ran earlier in the pass, which keeps it: that is
    /// the rule. It notes the contest, which leaves the record of reads
    /// incomplete (`Dependencies::complete`). An evaluation of changed cells
    /// finds cells held from before the edit, which says nothing about who a
    /// full evaluation gives them to, so it leaves the decision to one.
    pub(crate) fn contests_a_cell(
        &mut self,
        anchor: CellReferenceIndex,
        cells: &[CellReferenceIndex],
    ) -> bool {
        if !self.evaluation.in_pass || cells.is_empty() {
            return false;
        }
        if self.evaluation.only.is_none() {
            self.evaluation.contested = true;
            return false;
        }
        self.evaluation.restart = Some(Restart::Contest(anchor));
        true
    }

    /// In an evaluation of changed cells, abandons the pass on behalf of the
    /// dynamic anchor at `anchor`, the root that just ran, whatever it
    /// returned, when the last full evaluation did not list it, another
    /// array comes after it in sheet order, and it read another formula or a
    /// spill cell. This pass ran it after the arrays the last full evaluation
    /// listed. A full evaluation runs it in its place in sheet order, before
    /// the later array has spilled, and runs the formulas it reads in its
    /// turn: what they read then can say that the later array reads its own
    /// spill, a loop. The full evaluation decides.
    pub(crate) fn new_array_takes_a_turn(&mut self, anchor: CellReferenceIndex) -> bool {
        if self.evaluation.only.is_none()
            || !self.evaluation.in_pass
            || !self.evaluation.read_another_turn
            || self.evaluation.root != Some(anchor)
            || self.evaluation.fully_listed.contains(&key(anchor))
            || !self
                .evaluation
                .anchor_order
                .iter()
                .any(|listed| key(*listed) > key(anchor))
        {
            return false;
        }
        self.evaluation.restart = Some(Restart::PartialPass(anchor));
        true
    }

    /// Records, on behalf of the dynamic anchor at `anchor`, that its outcome
    /// depends on what the cells of the area its array needs hold: a value
    /// typed there blocks it, and clearing a blocking cell lets it spill.
    pub(crate) fn note_spill_area(&mut self, anchor: CellReferenceIndex, width: i32, height: i32) {
        if self.evaluation.in_pass {
            let area = Area::spilled_from(anchor, width, height);
            self.evaluation.dependencies.needs.insert(key(anchor), area);
        }
    }

    /// In an evaluation of changed cells, follows an array at `anchor` that is
    /// about to write `cells` and clear `clears`: whoever reads a cell that
    /// changes and was not set to run joins the pass. Returns `false`, with
    /// the pass abandoned, when a formula that may have read such a cell
    /// already ran, the anchor among them: its own formula then reads its
    /// spill through others, a loop.
    pub(crate) fn follow_spill(
        &mut self,
        anchor: CellReferenceIndex,
        cells: &[CellKey],
        clears: &[CellKey],
    ) -> bool {
        if self.evaluation.only.is_none() || !self.evaluation.in_pass {
            return true;
        }
        let before = self.evaluation.dependencies.output(key(anchor));
        let changed: Vec<Area> = cells
            .iter()
            .filter(|cell| before.is_none_or(|area| !area.contains(**cell)))
            .chain(clears)
            .map(|cell| Area::cell(*cell))
            .collect();
        if changed.is_empty() {
            return true;
        }
        if self.evaluation.ran_ahead.contains(&key(anchor)) {
            self.evaluation.restart = Some(Restart::PartialPass(anchor));
            return false;
        }
        let readers = self
            .evaluation
            .dependencies
            .dependents(changed, Some(key(anchor)));
        let mut joining: Vec<CellReferenceIndex> = Vec::new();
        for reader in readers {
            if self.evaluation.cells.contains_key(&reader)
                || self.runs_before(reader, key(anchor))
                || self.evaluation.ran_behind.contains(&reader)
            {
                self.evaluation.restart = Some(Restart::PartialPass(anchor));
                return false;
            }
            if self
                .evaluation
                .only
                .as_ref()
                .is_some_and(|only| only.contains(&reader))
            {
                continue;
            }
            let (sheet, row, column) = reader;
            joining.push(CellReferenceIndex { sheet, row, column });
        }
        joining.sort_by_key(|cell| key(*cell));
        if let Some(only) = self.evaluation.only.as_mut() {
            only.extend(joining.iter().map(|cell| key(*cell)));
        }
        self.evaluation.pending.extend(joining);
        true
    }

    /// In an evaluation of changed cells, whether `reader` is an anchor that
    /// a full evaluation runs before the array at `anchor`, which is not yet
    /// in the order when it became an array in this pass. A full evaluation
    /// would then see `reader` read what `anchor` writes before it writes it,
    /// restart, and learn a new order (`RestartLog`), which this evaluation
    /// does not: it gives up instead, and the full evaluation learns it.
    fn runs_before(&self, reader: CellKey, anchor: CellKey) -> bool {
        let ranks = &self.evaluation.anchor_ranks;
        match (ranks.get(&reader), ranks.get(&anchor)) {
            (Some(reader), Some(anchor)) => reader < anchor,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// In an evaluation of changed cells, whether `formula`, which just ran
    /// again while an array was the root, now reads a formula it did not read
    /// before, or no longer reads one it did, so that a full evaluation would
    /// run that formula in another array's turn than it did. A full
    /// evaluation runs every formula an array reads, directly or not, when
    /// that array's turn comes, unless an earlier array ran it. What runs in
    /// which turn decides whether a spill is read before its own array ran,
    /// and so whether the full evaluation restarts and learns a new order
    /// (`RestartLog`). While every formula reads the formulas it read before,
    /// that stays as it was. Reads are compared cell by cell: a range that
    /// grew or shrank changes only the cells it gained or lost.
    fn reads_moved_under_an_array(&mut self, formula: CellKey) -> bool {
        let Some(root) = self.evaluation.root else {
            return false;
        };
        let Some(&turn) = self.evaluation.anchor_ranks.get(&key(root)) else {
            return false;
        };
        if self.evaluation.only.is_none() {
            return false;
        }
        let empty = Reads::default();
        let before = self.evaluation.read_before.get(&formula).unwrap_or(&empty);
        let now = self
            .evaluation
            .dependencies
            .reads
            .get(&formula)
            .unwrap_or(&empty);
        let mut cells: Vec<CellKey> = Vec::new();
        cells.extend(now.cells.iter().filter(|cell| !before.include(**cell)));
        cells.extend(before.cells.iter().filter(|cell| !now.include(**cell)));
        let mut areas: Vec<(Area, &Reads)> = Vec::new();
        areas.extend(
            now.areas
                .iter()
                .filter(|area| !before.areas.contains(area))
                .map(|area| (*area, before)),
        );
        areas.extend(
            before
                .areas
                .iter()
                .filter(|area| !now.areas.contains(area))
                .map(|area| (*area, now)),
        );
        let areas: Vec<(Area, Reads)> = areas
            .into_iter()
            .map(|(area, other)| {
                (
                    area,
                    Reads {
                        cells: other.cells.clone(),
                        areas: other.areas.clone(),
                    },
                )
            })
            .collect();
        for (area, other) in areas {
            let Ok((last_row, last_column)) = self.used_area(area.sheet) else {
                return true;
            };
            let clipped = Area {
                row2: area.row2.min(last_row),
                column2: area.column2.min(last_column),
                ..area
            };
            if clipped.row1 <= clipped.row2 && clipped.column1 <= clipped.column2 {
                cells.extend(clipped.cells().filter(|cell| !other.include(*cell)));
            }
        }
        self.turns_move(turn, cells, Vec::new())
    }

    /// Whether a formula that stopped being one, `formula`, read formulas in
    /// the turn it ran in, so that they now run in a later one (see
    /// `reads_moved_under_an_array`). An array that stopped being one is
    /// always taken to: its own turn is gone from the order.
    fn reads_gone_with(&mut self, formula: CellKey, was_an_array: bool) -> bool {
        if was_an_array {
            return true;
        }
        let ranks = &self.evaluation.anchor_ranks;
        let Some(turn) = self
            .evaluation
            .reached_by
            .get(&formula)
            .and_then(|array| ranks.get(array))
            .copied()
        else {
            return false;
        };
        let Some(before) = self.evaluation.read_before.get(&formula) else {
            return false;
        };
        let cells = before.cells.to_vec();
        let areas = before.areas.to_vec();
        self.turns_move(turn, cells, areas)
    }

    /// Whether any formula among `cells` and in `areas`, as far as the used
    /// area of each sheet, ran in the turn of the array ranked `turn` or in a
    /// later one, while arrays come after that turn: one whose turn could
    /// change. A formula that ran in an earlier array's turn stays there, and
    /// in the last array's turn every array has run.
    fn turns_move(&mut self, turn: usize, mut cells: Vec<CellKey>, areas: Vec<Area>) -> bool {
        if turn + 1 >= self.evaluation.anchor_ranks.len() {
            return false;
        }
        for area in areas {
            let Ok((last_row, last_column)) = self.used_area(area.sheet) else {
                return true;
            };
            let clipped = Area {
                row2: area.row2.min(last_row),
                column2: area.column2.min(last_column),
                ..area
            };
            if clipped.row1 <= clipped.row2 && clipped.column1 <= clipped.column2 {
                cells.extend(clipped.cells());
            }
        }
        cells.into_iter().any(|cell| {
            let is_formula = self
                .fetch_cell(CellReferenceIndex {
                    sheet: cell.0,
                    row: cell.1,
                    column: cell.2,
                })
                .as_deref()
                .and_then(FormulaCell::of)
                .is_some();
            let ranks = &self.evaluation.anchor_ranks;
            let ran_in = self
                .evaluation
                .reached_by
                .get(&cell)
                .or(Some(&cell))
                .and_then(|array| ranks.get(array))
                .copied()
                .unwrap_or(usize::MAX);
            is_formula && ran_in >= turn
        })
    }

    /// The formula cells whose formula calls a function in `VOLATILE`.
    fn volatile_formulas(&self) -> Vec<CellKey> {
        let mut found = Vec::new();
        for (sheet, worksheet) in self.sheets_with_formulas() {
            let volatile: Vec<bool> = worksheet
                .shared_formulas
                .iter()
                .map(|formula| {
                    let upper = formula.to_uppercase();
                    VOLATILE.iter().any(|name| upper.contains(name))
                })
                .collect();
            if !volatile.contains(&true) {
                continue;
            }
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if let Some(formula) = FormulaCell::of(&cell) {
                    if volatile.get(formula.f as usize).copied().unwrap_or(false) {
                        found.push((sheet, row, column));
                    }
                }
            }
        }
        found
    }

    /// Sets how many formulas deep the evaluation may recurse. A formula that
    /// reads a formula that reads a formula, and so on, uses the stack of the
    /// thread for every step. Beyond this limit the evaluation unwinds and
    /// carries on from where it stopped instead of going deeper, so the limit
    /// bounds the stack used and never changes a result. Lower it where the
    /// stack is small. The least it can be is 1. See also
    /// `set_max_evaluation_stack`: whichever limit is reached first applies.
    pub fn set_max_evaluation_depth(&mut self, max_depth: usize) {
        self.evaluation.max_depth = max_depth.max(1);
    }

    /// The limit set by `set_max_evaluation_depth`.
    pub fn get_max_evaluation_depth(&self) -> usize {
        self.evaluation.max_depth
    }

    /// Sets how many bytes of stack the evaluation may use before it unwinds,
    /// counted from the first formula of the recursion. The evaluation can
    /// overshoot by what one formula needs, so leave room: a quarter of the
    /// stack is a reasonable value.
    pub fn set_max_evaluation_stack(&mut self, bytes: usize) {
        self.evaluation.max_stack = bytes;
    }

    /// The limit set by `set_max_evaluation_stack`.
    pub fn get_max_evaluation_stack(&self) -> usize {
        self.evaluation.max_stack
    }

    /// The sheets that can hold a formula, with their index. A formula cell
    /// points into the shared formulas of its sheet, so a sheet that has none
    /// holds only constants: no formula, no anchor, and no spill cell that
    /// still has one. Such a sheet is not walked at all. In a workbook that is
    /// mostly data, walking the constants cost more than running the formulas.
    fn sheets_with_formulas(&self) -> impl Iterator<Item = (u32, &Worksheet)> {
        self.workbook
            .worksheets
            .iter()
            .enumerate()
            .filter(|(_, worksheet)| !worksheet.shared_formulas.is_empty())
            .map(|(sheet, worksheet)| (sheet as u32, worksheet))
    }

    /// Every formula cell, in natural `(sheet, row, column)` order. The other
    /// cells are left out: there is nothing to evaluate in a constant, and a
    /// spill cell holds what its anchor, a formula, writes.
    fn formula_positions(&self) -> Vec<CellReferenceIndex> {
        let mut found = Vec::new();
        for (sheet, worksheet) in self.sheets_with_formulas() {
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if FormulaCell::of(&cell).is_some() {
                    found.push(CellReferenceIndex { sheet, row, column });
                }
            }
        }
        found
    }

    /// Every dynamic anchor and every spill cell of a dynamic anchor, as they
    /// are now, in natural order, which is the order the sheets give their
    /// cells in.
    fn dynamic_spills(&self) -> Vec<(CellReferenceIndex, Cell)> {
        let mut found = Vec::new();
        for (sheet, worksheet) in self.sheets_with_formulas() {
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if !matches!(*cell, Cell::ArrayFormula { .. } | Cell::SpillCell { .. }) {
                    continue;
                }
                let position = CellReferenceIndex { sheet, row, column };
                if self.belongs_to_a_dynamic_array(position, &cell) {
                    found.push((position, cell.into_owned()));
                }
            }
        }
        found
    }

    /// Puts the dynamic anchors and their spill cells back to `snapshot`,
    /// removing the spill cells written since.
    fn restore_dynamic_spills(&mut self, snapshot: &[(CellReferenceIndex, Cell)]) {
        let written_since: Vec<CellReferenceIndex> = self
            .dynamic_spills()
            .into_iter()
            .filter(|(_, cell)| matches!(cell, Cell::SpillCell { .. }))
            .map(|(position, _)| position)
            .collect();
        for position in written_since {
            if let Ok(worksheet) = self.workbook.worksheet_mut(position.sheet) {
                let _ = worksheet.cell_clear_contents(position.row, position.column);
            }
        }
        for (position, cell) in snapshot {
            if let Ok(worksheet) = self.workbook.worksheet_mut(position.sheet) {
                let _ = worksheet.update_cell(position.row, position.column, cell.clone());
            }
        }
    }

    fn belongs_to_a_dynamic_array(&self, position: CellReferenceIndex, cell: &Cell) -> bool {
        match cell {
            Cell::ArrayFormula {
                kind: ArrayKind::Dynamic,
                ..
            } => true,
            Cell::SpillCell { a, .. } => matches!(
                self.fetch_cell(CellReferenceIndex {
                    sheet: position.sheet,
                    row: a.0,
                    column: a.1,
                })
                .as_deref(),
                Some(Cell::ArrayFormula {
                    kind: ArrayKind::Dynamic,
                    ..
                })
            ),
            _ => false,
        }
    }

    /// Brings `anchor_order` in line with `current`, the dynamic anchors that
    /// exist now in natural order: anchors that are gone are dropped, new
    /// ones are appended in natural order, the rest keep their relative order.
    fn sync_anchor_order(&mut self, current: &[CellReferenceIndex]) {
        let current_set: HashSet<CellReferenceIndex> = current.iter().copied().collect();
        let order = &mut self.evaluation.anchor_order;
        order.retain(|anchor| current_set.contains(anchor));
        let known: HashSet<CellReferenceIndex> = order.iter().copied().collect();
        order.extend(current.iter().copied().filter(|a| !known.contains(a)));
    }

    fn is_dynamic_anchor(&self, cell: CellReferenceIndex) -> bool {
        matches!(
            self.fetch_cell(cell).as_deref(),
            Some(Cell::ArrayFormula {
                kind: ArrayKind::Dynamic,
                ..
            })
        )
    }

    fn dynamic_anchors_in_natural_order(&self) -> Vec<CellReferenceIndex> {
        let mut found = Vec::new();
        for (sheet, worksheet) in self.sheets_with_formulas() {
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if matches!(
                    *cell,
                    Cell::ArrayFormula {
                        kind: ArrayKind::Dynamic,
                        ..
                    }
                ) {
                    found.push(CellReferenceIndex { sheet, row, column });
                }
            }
        }
        found
    }

    /// One pass over the workbook: anchors first, then every formula. Returns
    /// the reason the pass had to be abandoned, if any.
    fn run_pass(&mut self, circular_anchors: &[CellKey]) -> Option<Restart> {
        self.evaluation.circular = circular_anchors.iter().copied().collect();
        self.evaluation.known_circular = self.evaluation.circular.clone();
        self.evaluation.contested = false;
        self.evaluation.dependencies.clear();
        self.evaluation.reached_by.clear();
        // dynamic links (HYPERLINK) are rebuilt on every evaluation
        self.links.clear();
        let anchors = self.evaluation.anchor_order.clone();
        let formulas = self.formula_positions();
        self.evaluation.formulas_in_last_pass = formulas.len();
        self.run_pass_over(anchors.into_iter().chain(formulas).collect(), None)
    }

    /// Evaluates `roots` in turn, each with what it reads. With `only`, a
    /// formula not in it keeps its value and is not run: an evaluation of
    /// changed cells. Returns the reason the pass had to be abandoned, if any.
    fn run_pass_over(
        &mut self,
        roots: Vec<CellReferenceIndex>,
        only: Option<HashSet<CellKey, KeyBuild>>,
    ) -> Option<Restart> {
        if only.is_some() {
            self.evaluation.circular.clear();
            self.evaluation.known_circular.clear();
        }
        let state = &mut self.evaluation;
        state.shared.clear();
        state.met_loop.clear();
        state.cells.clear();
        state.stack.clear();
        state.seen.clear();
        state.seen_ranges.clear();
        // What an abandoned pass wrote is undone before the next one starts.
        state.used_areas.clear();
        state.lookup_vectors.clear();
        state.lookup_vector_cells = 0;
        state.lookup_vectors_read = 0;
        state.restart = None;
        state.depth = 0;
        state.unwinding = false;
        state.only = only;
        state.pending.clear();
        state.in_pass = true;
        self.clear_variable_stack();
        self.clear_lambdas();

        let mut restart = None;
        let mut next = roots;
        while !next.is_empty() {
            for cell in next {
                let was_an_array = self.evaluation.only.is_some() && self.is_dynamic_anchor(cell);
                self.evaluation.root = Some(cell);
                self.evaluation.read_another_turn = false;
                self.evaluate_cell(cell);
                if self.evaluation.restart.is_none()
                    && (was_an_array || self.is_dynamic_anchor(cell))
                {
                    self.new_array_takes_a_turn(cell);
                }
                if self.evaluation.restart.is_some() {
                    restart = self.evaluation.restart.take();
                    break;
                }
            }
            if restart.is_some() {
                break;
            }
            next = std::mem::take(&mut self.evaluation.pending);
        }
        self.evaluation.pending.clear();
        debug_assert!(
            self.evaluation
                .used_areas
                .iter()
                .all(|(&sheet, &area)| self.used_area_covers(sheet, area)),
            "a used area kept in the pass misses a cell the pass wrote"
        );
        self.evaluation.in_pass = false;
        self.evaluation.root = None;
        self.evaluation.only = None;
        self.evaluation.shared.clear();
        self.evaluation.lookup_vectors.clear();
        self.evaluation.lookup_vector_cells = 0;
        restart
    }

    /// The value of a cell, evaluating it first if it is a formula that has
    /// not been evaluated in this pass. Reads are performed on behalf of the
    /// cell on top of the stack.
    pub(crate) fn evaluate_cell(&mut self, cell_reference: CellReferenceIndex) -> CalcResult {
        if self.evaluation.restart.is_some() || self.evaluation.unwinding {
            // The pass is being abandoned, or the recursion is unwinding;
            // nothing computed now is kept. This comes before anything is put
            // on record: a read that was not made is nobody's dependency.
            return CalcResult::EmptyCell;
        }
        if let Some(reader) = self.reader() {
            self.evaluation
                .dependencies
                .add_cell(reader, key(cell_reference));
            self.evaluation
                .shared
                .read_cell(reader, key(cell_reference));
        }
        // The cell is looked at, not cloned: what is needed of it is copied
        // out, and the sheet is free again before anything else is evaluated.
        enum Found {
            Nothing,
            Spill((i32, i32)),
            Formula(FormulaCell),
            Constant(CalcResult),
        }
        let found = match self.fetch_cell(cell_reference).as_deref() {
            None | Some(Cell::EmptyCell { .. }) => Found::Nothing,
            Some(Cell::SpillCell { a, .. }) => Found::Spill(*a),
            Some(cell) => match FormulaCell::of(cell) {
                Some(formula_cell) => Found::Formula(formula_cell),
                None => Found::Constant(self.get_cell_value(cell, cell_reference)),
            },
        };
        match found {
            Found::Nothing => {
                self.record_seen(cell_reference, Seen::Empty);
                CalcResult::EmptyCell
            }
            Found::Spill(anchor) => {
                self.evaluation.shared.make_own();
                self.evaluation.read_another_turn = true;
                self.evaluate_spill_cell(cell_reference, anchor)
            }
            Found::Formula(formula_cell) => {
                if formula_cell.array.is_some() {
                    self.evaluation.shared.make_own();
                }
                if self.evaluation.root != Some(cell_reference) {
                    self.evaluation.read_another_turn = true;
                }
                self.evaluate_formula_cell(cell_reference, formula_cell)
            }
            Found::Constant(value) => value,
        }
    }

    /// A spill cell holds what its anchor wrote. Only a value written by the
    /// anchor in the current pass is a value; anything else is either the
    /// anchor's business (a CSE area is fixed and forwards to its anchor) or a
    /// leftover of a previous evaluation, which is read as empty or triggers a
    /// restart so that the anchor runs first.
    fn evaluate_spill_cell(
        &mut self,
        cell_reference: CellReferenceIndex,
        anchor: (i32, i32),
    ) -> CalcResult {
        let anchor_reference = CellReferenceIndex {
            sheet: cell_reference.sheet,
            row: anchor.0,
            column: anchor.1,
        };
        let kind = match self.fetch_cell(anchor_reference).as_deref() {
            Some(Cell::ArrayFormula { kind, .. }) => Some(kind.clone()),
            _ => None,
        };
        let Some(kind) = kind else {
            // An orphan: its anchor is gone. Nothing will ever write it again.
            self.record_seen(cell_reference, Seen::Empty);
            return CalcResult::EmptyCell;
        };
        let anchor_state = self.evaluation.cells.get(&key(anchor_reference)).copied();
        if matches!(kind, ArrayKind::Dynamic)
            && self.evaluation.in_pass
            && self.evaluation.only.is_some()
            && anchor_state != Some(CellState::Evaluated)
            && !self.evaluation.unwinding
        {
            if let Some(root) = self.evaluation.root {
                if root != anchor_reference && self.runs_before(key(root), key(anchor_reference)) {
                    self.evaluation.restart = Some(Restart::PartialPass(anchor_reference));
                    return CalcResult::EmptyCell;
                }
            }
        }
        match (kind, anchor_state) {
            // Written by the anchor in this pass.
            (_, Some(CellState::Evaluated)) => self.stored_value(cell_reference),
            // A CSE area is fixed: its anchor is evaluated first and the cell
            // holds what it wrote. If the anchor is running, this read closes a
            // cycle, which `evaluate_cell` reports.
            (ArrayKind::Cse, Some(CellState::Evaluating)) => self.evaluate_cell(anchor_reference),
            (ArrayKind::Cse, None) => {
                self.evaluate_cell(anchor_reference);
                self.stored_value(cell_reference)
            }
            // The anchor is running and this read is on its behalf: the area
            // counts as empty until the anchor commits. If the anchor then
            // writes this position, its inputs depended on its own output.
            (ArrayKind::Dynamic, Some(CellState::Evaluating)) => {
                self.record_seen(cell_reference, Seen::Empty);
                CalcResult::EmptyCell
            }
            // Left over from a previous evaluation: the anchor should have run
            // before anyone read its cells. Restart with it before the reader.
            // Outside a pass there is no driver, so the anchor is simply
            // evaluated now.
            (ArrayKind::Dynamic, None) => {
                if self.evaluation.in_pass && self.evaluation.only.is_some() {
                    // An evaluation of changed cells runs the arrays first, so
                    // this one either keeps the cells it has or is set to run
                    // and has not yet: it runs now, and the read starts over.
                    let runs = self
                        .evaluation
                        .only
                        .as_ref()
                        .is_some_and(|only| only.contains(&key(anchor_reference)));
                    if !runs {
                        return self.stored_value(cell_reference);
                    }
                    self.evaluate_cell(anchor_reference);
                    self.evaluate_cell(cell_reference)
                } else if self.evaluation.in_pass {
                    // Inside a pass the driver has always set the root.
                    let reader = self.evaluation.root.unwrap_or(anchor_reference);
                    self.evaluation.restart = Some(Restart::StaleRead {
                        anchor: anchor_reference,
                        reader,
                        cell: cell_reference,
                    });
                    CalcResult::EmptyCell
                } else {
                    self.evaluate_cell(anchor_reference);
                    self.stored_value(cell_reference)
                }
            }
        }
    }

    fn evaluate_formula_cell(
        &mut self,
        cell_reference: CellReferenceIndex,
        cell: FormulaCell,
    ) -> CalcResult {
        let key = key(cell_reference);
        match self.evaluation.cells.get(&key) {
            Some(CellState::Evaluating) => {
                self.mark_cycle(cell_reference);
                return circular_reference(cell_reference);
            }
            Some(CellState::Evaluated) => return self.stored_value(cell_reference),
            None => {}
        }
        if let Some(only) = &self.evaluation.only {
            if !only.contains(&key) {
                return self.stored_value(cell_reference);
            }
        }
        self.evaluation.cells.insert(key, CellState::Evaluating);
        if self.evaluation.in_pass && self.evaluation.only.is_none() {
            if let Some(root) = self.evaluation.root {
                if root != cell_reference && self.evaluation.anchor_order.contains(&root) {
                    let array = (root.sheet, root.row, root.column);
                    self.evaluation.reached_by.insert(key, array);
                }
            }
        }
        // Everything above this length is this cell and what it needs.
        let base = self.evaluation.stack.len();
        self.evaluation.stack.push(cell_reference);
        if self.too_deep() {
            // Too deep. The cell is not run: it stays on the stack, still
            // `Evaluating`, and so will every cell above it as the recursion
            // unwinds. They are run again from the top once it has.
            self.evaluation.unwinding = true;
            return CalcResult::EmptyCell;
        }
        let result = self.run_top(cell_reference, cell);
        if self.evaluation.depth > 0 || !self.evaluation.unwinding {
            return result;
        }
        // This is the outermost formula and the recursion below it got too
        // deep. It has unwound: nothing is running, and the stack holds this
        // cell and the cells it is waiting for, the deepest on top, none of
        // them evaluated. Run them from the top. A cell that completes leaves
        // the stack and the one below finds it evaluated. A cell that reads
        // further down than the limit allows unwinds again, with more cells on
        // the stack, and the replay carries on from the new top. Every cell is
        // pushed once in a pass, so this ends.
        self.replay(base);
        if self.evaluation.restart.is_some() {
            return CalcResult::EmptyCell;
        }
        self.stored_value(cell_reference)
    }

    /// Whether the recursion has gone as deep as it is allowed to, in formulas
    /// or in stack. Never true for the outermost formula, which has to run.
    fn too_deep(&mut self) -> bool {
        let here = stack_address();
        if self.evaluation.depth == 0 {
            self.evaluation.stack_base = here;
            return false;
        }
        self.evaluation.depth >= self.evaluation.max_depth
            || self.evaluation.stack_base.abs_diff(here) >= self.evaluation.max_stack
    }

    /// Runs the cells left on the stack above `base` by an unwind, from the
    /// top, until they are all evaluated or the pass is abandoned.
    fn replay(&mut self, base: usize) {
        while self.evaluation.unwinding {
            self.evaluation.unwinding = false;
            while self.evaluation.stack.len() > base
                && !self.evaluation.unwinding
                && self.evaluation.restart.is_none()
            {
                let Some(&top) = self.evaluation.stack.last() else {
                    break;
                };
                let formula_cell = self.fetch_cell(top).as_deref().and_then(FormulaCell::of);
                match formula_cell {
                    Some(cell) => {
                        self.run_top(top, cell);
                    }
                    None => {
                        // Not expected: nothing replaces a formula during a
                        // pass. Let go of it rather than loop on it.
                        self.evaluation.stack.pop();
                        self.evaluation.cells.insert(key(top), CellState::Evaluated);
                    }
                }
            }
        }
    }

    /// Runs the formula of the cell on top of the stack, stores the result and
    /// takes the cell off the stack. If the pass is being abandoned nothing is
    /// stored. If the recursion is unwinding nothing is stored either, and the
    /// cell stays on the stack, `Evaluating`: it has not been evaluated yet.
    /// A read that closes a loop through it is then still a cycle.
    fn run_top(&mut self, cell_reference: CellReferenceIndex, cell: FormulaCell) -> CalcResult {
        let key = key(cell_reference);
        // A formula can attach a link to its cell as it runs (HYPERLINK). A
        // run that was abandoned to an unwind may have attached one on the
        // strength of values it never really read; this run decides afresh.
        if !self.links.is_empty() {
            self.links.remove(&key);
        }
        self.evaluation.depth += 1;
        let result = if self.evaluation.known_circular.contains(&key) {
            // Known to be on a loop, the formula is not run: what it read on
            // its way into the loop stays on record.
            circular_reference(cell_reference)
        } else {
            if self.evaluation.in_pass {
                let before = self.evaluation.dependencies.forget(key);
                if self.evaluation.only.is_some() {
                    self.evaluation
                        .read_before
                        .entry(key)
                        .or_insert_with(|| before.unwrap_or_default());
                }
            }
            self.compute_formula(cell_reference, cell.f)
        };
        self.evaluation.depth -= 1;
        if self.evaluation.unwinding {
            return CalcResult::EmptyCell;
        }
        // The cell may have been found on a cycle while it ran.
        let result = if self.evaluation.circular.contains(&key) {
            circular_reference(cell_reference)
        } else {
            result
        };
        if self.evaluation.restart.is_none() && self.reads_moved_under_an_array(key) {
            self.evaluation.restart = Some(Restart::PartialPass(cell_reference));
        }
        let stored = if self.evaluation.restart.is_some() {
            // Abandoned pass: store nothing.
            Ok(())
        } else {
            self.set_cells_with_result(cell_reference, cell, &result)
        };
        self.evaluation.stack.pop();
        if let Err(message) = stored {
            // Not expected to happen; keep the cell from being evaluated again.
            self.evaluation.cells.insert(key, CellState::Evaluated);
            return CalcResult::new_error(Error::ERROR, cell_reference, message);
        }
        if self.evaluation.restart.is_some() {
            return CalcResult::EmptyCell;
        }
        if cell.array.is_some() && self.evaluation.in_pass {
            let (width, height) = match self.fetch_cell(cell_reference).as_deref() {
                Some(Cell::ArrayFormula { r, .. }) => *r,
                _ => (1, 1),
            };
            self.evaluation
                .dependencies
                .record_output(key, Area::spilled_from(cell_reference, width, height));
        }
        self.evaluation.cells.insert(key, CellState::Evaluated);
        // Return what was stored, so that a dependent evaluated in this pass
        // sees the same value it would read from the sheet later: the first
        // element of a spilled array, or the error the result was turned into.
        self.stored_value(cell_reference)
    }

    /// Runs the parsed formula and turns a reference into a value or an array.
    fn compute_formula(&mut self, cell_reference: CellReferenceIndex, formula: i32) -> CalcResult {
        // Shares the formula, it does not copy it.
        let node =
            Arc::clone(&self.parsed_formulas[cell_reference.sheet as usize][formula as usize].0);
        match self.evaluate_node_in_context(&node, cell_reference) {
            CalcResult::Range { left, right } => {
                if left == right {
                    self.evaluate_cell(left)
                } else {
                    let height = right.row - left.row + 1;
                    let width = right.column - left.column + 1;
                    if cell_reference.row + height - 1 > LAST_ROW
                        || cell_reference.column + width - 1 > LAST_COLUMN
                    {
                        CalcResult::new_error(
                            Error::SPILL,
                            cell_reference,
                            "Spill would exceed worksheet bounds".to_string(),
                        )
                    } else {
                        CalcResult::Array(self.evaluate_range(left, right))
                    }
                }
            }
            CalcResult::Lambda(_) => CalcResult::new_error(
                Error::CALC,
                cell_reference,
                "A LAMBDA was returned but not called".to_string(),
            ),
            result => result,
        }
    }

    /// The value currently stored at a position, empty if there is no cell.
    fn stored_value(&self, cell_reference: CellReferenceIndex) -> CalcResult {
        match self.fetch_cell(cell_reference) {
            Some(cell) => self.get_cell_value(&cell, cell_reference),
            None => CalcResult::EmptyCell,
        }
    }

    /// A read closed a loop at `from`: every cell on the stack from `from` to the
    /// top is on the loop. They all store `#CIRC!`, whatever their formula would
    /// have made of the error, so that the verdict does not depend on where the
    /// recursion entered the loop.
    fn mark_cycle(&mut self, from: CellReferenceIndex) {
        if self.evaluation.only.is_some() {
            self.evaluation.restart = Some(Restart::PartialPass(from));
            return;
        }
        let Some(start) = self.evaluation.stack.iter().rposition(|c| *c == from) else {
            return;
        };
        self.mark_stack_from(start);
    }

    /// A defined name's formula used itself: the name started when the
    /// stack held `cells_below` cells. The cells pushed since are on the
    /// loop and are marked as `mark_cycle` marks the cells of a loop of
    /// cells. A name that is evaluated for a cell takes that cell's place, so
    /// a loop that passes through another cell reaches that cell again and
    /// is found there first; a loop found here runs through names alone, and
    /// no cell is on it. Either way the formulas on the stack met a loop.
    pub(crate) fn mark_name_loop(&mut self, cells_below: usize) {
        let start = cells_below;
        if start >= self.evaluation.stack.len() {
            self.note_loop_met();
            return;
        }
        if self.evaluation.only.is_some() {
            self.evaluation.restart = Some(Restart::PartialPass(self.evaluation.stack[start]));
            return;
        }
        self.mark_stack_from(start);
    }

    /// Marks every cell of the stack from `start` to the top circular, and
    /// notes that the formulas on the stack met a loop.
    fn mark_stack_from(&mut self, start: usize) {
        for cell in &self.evaluation.stack[start..] {
            self.evaluation.circular.insert(key(*cell));
        }
        self.note_loop_met();
    }

    /// The formula on whose behalf a read is being made now, if a pass is
    /// running one.
    fn reader(&self) -> Option<CellKey> {
        if !self.evaluation.in_pass || self.evaluation.abandoning() {
            return None;
        }
        self.evaluation.stack.last().map(|cell| key(*cell))
    }

    /// Records that the formula running now read the range from `left` to
    /// `right` (`Dependencies`).
    pub(crate) fn note_area_read(&mut self, left: CellReferenceIndex, right: CellReferenceIndex) {
        let Some(reader) = self.reader() else {
            return;
        };
        for sheet in [left.sheet, right.sheet] {
            let area = Area {
                sheet,
                row1: left.row.min(right.row),
                column1: left.column.min(right.column),
                row2: left.row.max(right.row),
                column2: left.column.max(right.column),
            };
            self.evaluation.dependencies.add_area(reader, area);
            self.evaluation.shared.read_area(reader, area);
        }
    }

    /// Records what the formula being evaluated found at a position, together
    /// with the root of the current recursion, the cell the driver is
    /// evaluating. The first record of each kind is kept. Reads made outside
    /// a pass are nobody's dependency.
    pub(crate) fn record_seen(&mut self, position: CellReferenceIndex, seen: Seen) {
        self.evaluation.record_seen(position, seen);
    }

    /// Records that the formula being evaluated depends on every position of a
    /// rectangle and found them all empty, on behalf of the root. Used for the
    /// part of a whole-column or whole-row range that a walk skips because it
    /// lies outside the sheet's used area (`clip_to_used_area`).
    pub(crate) fn record_seen_empty_range(
        &mut self,
        sheet: u32,
        row1: i32,
        column1: i32,
        row2: i32,
        column2: i32,
    ) {
        if !self.evaluation.in_pass
            || self.evaluation.abandoning()
            || row1 > row2
            || column1 > column2
        {
            return;
        }
        if let Some(root) = self.evaluation.root {
            let range = SeenRange {
                root,
                sheet,
                row1,
                column1,
                row2,
                column2,
            };
            self.note_empty_read_for_sharing(&range);
            self.evaluation.seen_ranges.push(range);
        }
    }

    /// Clips a whole-column or whole-row range to the sheet's used area, so
    /// that a function walking it visits only the cells that can hold
    /// something. Returns the bottom-right corner to walk to. The cells the
    /// walk will skip are put on record as read empty first: the formula
    /// depends on them, and a spill into them must restart the pass, however
    /// the used area changes while the walk runs.
    pub(crate) fn clip_to_used_area(
        &mut self,
        sheet: u32,
        row1: i32,
        column1: i32,
        row2: i32,
        column2: i32,
    ) -> Result<(i32, i32), String> {
        let whole_rows = row1 == 1 && row2 == LAST_ROW;
        let whole_columns = column1 == 1 && column2 == LAST_COLUMN;
        if !whole_rows && !whole_columns {
            return Ok((row2, column2));
        }
        let (max_row, max_column) = self.used_area(sheet)?;
        let last_row = if whole_rows { max_row } else { row2 };
        let last_column = if whole_columns { max_column } else { column2 };
        // The remainder: the rows below the used area over the whole width,
        // and the columns beyond it within the rows that are walked.
        self.record_seen_empty_range(sheet, last_row + 1, column1, row2, column2);
        self.record_seen_empty_range(sheet, row1, last_column + 1, last_row, column2);
        Ok((last_row, last_column))
    }

    /// The last row and the last column of the sheet's used area, the cells
    /// that hold something (`content_extent`). Finding it walks every cell of
    /// the sheet. Inside a pass it is found once and kept, and every cell the
    /// pass writes, an array formula's or a spill's, is added to it
    /// (`note_cells_written`). A cell the pass removes is not taken away: an
    /// area that is too large only makes a walk visit cells that are empty.
    /// Outside a pass, and while the pass is abandoned or the recursion
    /// unwinds, it is found every time.
    pub(crate) fn used_area(&mut self, sheet: u32) -> Result<(i32, i32), String> {
        let keep = self.evaluation.in_pass && !self.evaluation.abandoning();
        if keep {
            if let Some(&area) = self.evaluation.used_areas.get(&sheet) {
                return Ok(area);
            }
        }
        let area = content_extent(
            self.workbook
                .worksheet(sheet)
                .map_err(|_| format!("Invalid worksheet index: '{sheet}'"))?,
        );
        if keep {
            self.evaluation.used_areas.insert(sheet, area);
        }
        Ok(area)
    }

    /// Whether `area` reaches every cell of the sheet that holds something.
    /// Checked for every used area kept when a pass ends, rather than each
    /// time one is used, since finding out walks every cell of the sheet.
    fn used_area_covers(&self, sheet: u32, (max_row, max_column): (i32, i32)) -> bool {
        match self.workbook.worksheet(sheet) {
            Ok(worksheet) => {
                let (last_row, last_column) = content_extent(worksheet);
                last_row <= max_row && last_column <= max_column
            }
            Err(_) => true,
        }
    }

    /// Adds cells the pass wrote, up to (`last_row`, `last_column`), to the
    /// used area kept for the sheet, if one is (see `used_area`).
    pub(crate) fn note_cells_written(&mut self, sheet: u32, last_row: i32, last_column: i32) {
        if let Some((max_row, max_column)) = self.evaluation.used_areas.get_mut(&sheet) {
            *max_row = (*max_row).max(last_row);
            *max_column = (*max_column).max(last_column);
        }
    }

    /// Checks, on behalf of the dynamic anchor about to commit, whether writing
    /// spill cells at `writes` and removing its own spill cells at `clears` would
    /// contradict what a formula read earlier in this pass. If so, the pass is
    /// abandoned so that it can start again with the anchor first, and `true`
    /// is returned: the anchor must not write anything. When only the removals
    /// contradict, the cells were stale, and they go, whoever they blocked:
    /// they are history, not the anchor's output. A write that contradicts a
    /// read the anchor depends on was found before
    /// (`spill_feeds_its_anchor`).
    pub(crate) fn spill_contradicts_a_read(
        &mut self,
        anchor: CellReferenceIndex,
        writes: &[CellKey],
        clears: &[CellKey],
    ) -> bool {
        if !self.evaluation.in_pass {
            return false;
        }
        let seen = &self.evaluation.seen;
        let ranges = &self.evaluation.seen_ranges;
        let contradicted_by_writes: Vec<CellReferenceIndex> = writes
            .iter()
            .filter_map(|p| seen.get(p).and_then(|record| record.empty))
            .chain(writes.iter().flat_map(|p| {
                ranges
                    .iter()
                    .filter(move |range| range.contains(*p))
                    .map(|range| range.root)
            }))
            .collect();
        let contradicted_by_clears: Vec<CellReferenceIndex> = clears
            .iter()
            .filter_map(|p| seen.get(p).and_then(|record| record.occupied))
            .collect();
        if contradicted_by_writes.is_empty() && contradicted_by_clears.is_empty() {
            return false;
        }
        let mut readers: Vec<CellReferenceIndex> = Vec::new();
        for root in &contradicted_by_writes {
            if *root != anchor && !readers.contains(root) {
                readers.push(*root);
            }
        }
        self.evaluation.restart = Some(if readers.is_empty() {
            Restart::StaleCells(anchor, clears.to_vec())
        } else {
            Restart::Conflict { anchor, readers }
        });
        true
    }

    /// Whether the dynamic anchor at `anchor`, about to spill over `writes`,
    /// depends on one of them: a read made on its own behalf found one
    /// empty, or the record of reads says its formula read one, or read a
    /// formula that did, and so on (`Dependencies::reaches`). Its inputs then
    /// depend on its own output, a loop. The record keeps every range a
    /// formula read whole, however far a function walked it: a `SUM` that
    /// stops at an error has still read its column, so the verdict does not
    /// depend on which cells happened to be walked, which differs with the
    /// used area an evaluation finds.
    ///
    /// A cell another array's spill holds (`held`) is not looked for in a
    /// full evaluation: the anchor is blocked there and never writes it, so
    /// reading it is no loop. A full evaluation starts with no array holding
    /// a cell, so whoever holds one took it earlier in the same pass. Asked
    /// before those spills block the anchor; a fed anchor is circular for
    /// the rest of the pass and stores `#CIRC!` instead of spilling. Its reads stay on record, so an array that writes
    /// what it read later in the pass restarts it, with that array first: the
    /// cell was empty only because the array had not run yet. Marked for the
    /// whole evaluation instead, the anchor would stay circular although in
    /// the order the restarts arrive at it reads that array's spill and is
    /// blocked by it.
    ///
    /// In an evaluation of changed cells, a loop is left to a full evaluation
    /// (`Restart::PartialPass`). Only a read made on the anchor's own behalf
    /// counts here: a formula set to run again has no record until it runs,
    /// and it may run after the anchor, as a new array does. The record is
    /// followed once the pass has run every formula (`spills_feed_anchors`).
    pub(crate) fn spill_feeds_its_anchor(
        &mut self,
        anchor: CellReferenceIndex,
        writes: &[CellKey],
        held: &[CellReferenceIndex],
    ) -> bool {
        if !self.evaluation.in_pass {
            return false;
        }
        let incremental = self.evaluation.only.is_some();
        let seen = &self.evaluation.seen;
        let own_ranges: Vec<&SeenRange> = self
            .evaluation
            .seen_ranges
            .iter()
            .filter(|range| range.root == anchor)
            .collect();
        let on_its_behalf = writes.iter().any(|position| {
            seen.get(position).and_then(|record| record.empty) == Some(anchor)
                || own_ranges.iter().any(|range| range.contains(*position))
        });
        let fed = on_its_behalf
            || (!incremental && {
                let spill = if held.is_empty() {
                    spill_areas(anchor, writes)
                } else {
                    unheld_runs(writes, held)
                };
                !spill.is_empty() && self.evaluation.dependencies.reaches(spill, key(anchor))
            });
        if !fed {
            return false;
        }
        if self.evaluation.only.is_some() {
            self.evaluation.restart = Some(Restart::PartialPass(anchor));
        } else {
            self.evaluation.circular.insert(key(anchor));
            self.note_loop_met();
        }
        true
    }

    /// Notes that the formulas on the stack met a loop (`met_loop`), and
    /// that the shared work in progress belongs to its formula alone.
    fn note_loop_met(&mut self) {
        let stack: Vec<CellKey> = self
            .evaluation
            .stack
            .iter()
            .map(|cell| key(*cell))
            .collect();
        self.evaluation.met_loop.extend(stack);
        self.evaluation.shared.make_own();
    }
}

/// The last row and the last column of the cells of `worksheet` that hold
/// something, `(1, 1)` for a sheet with none. An empty cell, the place a
/// spill or a cleared value left, or one that only carries a style, does not
/// count: a formula reads it as it reads no cell at all, so where formulas
/// stop walking a whole column depends on what the cells hold and not on
/// what they held once.
fn content_extent(worksheet: &Worksheet) -> (i32, i32) {
    let mut last = (1, 1);
    for (row, column, cell) in worksheet.sheet_data.cells() {
        if !matches!(*cell, Cell::EmptyCell { .. }) {
            last = (last.0.max(row), last.1.max(column));
        }
    }
    last
}

/// The cells `writes` an anchor spills over, its own cell left out, as at
/// most two rectangles (`spill_rectangles`).
fn spill_areas(anchor: CellReferenceIndex, writes: &[CellKey]) -> Vec<Area> {
    let (Some(last_row), Some(last_column)) = (
        writes.iter().map(|(_, row, _)| *row).max(),
        writes.iter().map(|(_, _, column)| *column).max(),
    ) else {
        return Vec::new();
    };
    spill_rectangles(key(anchor), last_row, last_column)
}

/// The cells of `writes` that `held` leaves out, as runs along a row. Both
/// list cells row by row and left to right, as `Model::spill_dynamic_array`
/// walks an anchor's area, so one walk along each finds them.
fn unheld_runs(writes: &[CellKey], held: &[CellReferenceIndex]) -> Vec<Area> {
    let in_order = |a: &CellKey, b: &CellKey| (a.1, a.2) < (b.1, b.2);
    debug_assert!(writes.windows(2).all(|pair| in_order(&pair[0], &pair[1])));
    debug_assert!(held
        .windows(2)
        .all(|pair| in_order(&key(pair[0]), &key(pair[1]))));
    let mut held = held.iter().map(|cell| key(*cell)).peekable();
    let mut runs: Vec<Area> = Vec::new();
    for &write in writes {
        while held.next_if(|cell| in_order(cell, &write)).is_some() {}
        if held.next_if(|cell| *cell == write).is_some() {
            continue;
        }
        let (sheet, row, column) = write;
        match runs.last_mut() {
            Some(run) if run.row1 == row && run.column2 + 1 == column => run.column2 = column,
            _ => runs.push(Area::cell((sheet, row, column))),
        }
    }
    runs
}

/// The spill of the anchor at `(sheet, row, column)` that reaches down to
/// `last_row` and right to `last_column`, its own cell left out: the rest of
/// its row and the rows below it.
fn spill_rectangles((sheet, row, column): CellKey, last_row: i32, last_column: i32) -> Vec<Area> {
    let mut areas = Vec::new();
    if last_column > column {
        areas.push(Area {
            sheet,
            row1: row,
            column1: column + 1,
            row2: row,
            column2: last_column,
        });
    }
    if last_row > row {
        areas.push(Area {
            sheet,
            row1: row + 1,
            column1: column,
            row2: last_row,
            column2: last_column,
        });
    }
    areas
}

pub(crate) fn circular_reference(cell_reference: CellReferenceIndex) -> CalcResult {
    CalcResult::new_error(
        Error::CIRC,
        cell_reference,
        "Circular reference detected".to_string(),
    )
}
