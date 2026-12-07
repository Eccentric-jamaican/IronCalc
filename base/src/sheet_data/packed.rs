use std::borrow::Cow;
use std::ops::{Deref, DerefMut};

use crate::expressions::token::Error;
use crate::types::{Cell, FormulaValue};

#[derive(Debug, Clone)]
pub(super) struct Slot {
    pub(super) column: i32,
    style: i32,
    kind: Kind,
}

#[derive(Debug, Clone)]
enum Kind {
    Empty,
    Boolean(bool),
    Number(f64),
    Error(Error),
    SharedString(i32),
    FormulaUnevaluated { f: i32 },
    FormulaBoolean { f: i32, v: bool },
    FormulaNumber { f: i32, v: f64 },
    Boxed(Box<Cell>),
}

fn pack(cell: Cell) -> Result<(i32, Kind), Cell> {
    Ok(match cell {
        Cell::EmptyCell { s } => (s, Kind::Empty),
        Cell::BooleanCell { v, s } => (s, Kind::Boolean(v)),
        Cell::NumberCell { v, s } => (s, Kind::Number(v)),
        Cell::ErrorCell { ei, s } => (s, Kind::Error(ei)),
        Cell::SharedString { si, s } => (s, Kind::SharedString(si)),
        Cell::CellFormula {
            f,
            s,
            v: FormulaValue::Unevaluated,
        } => (s, Kind::FormulaUnevaluated { f }),
        Cell::CellFormula {
            f,
            s,
            v: FormulaValue::Boolean(v),
        } => (s, Kind::FormulaBoolean { f, v }),
        Cell::CellFormula {
            f,
            s,
            v: FormulaValue::Number(v),
        } => (s, Kind::FormulaNumber { f, v }),
        other => return Err(other),
    })
}

impl Slot {
    pub(super) fn new(column: i32, cell: Cell) -> Slot {
        match pack(cell) {
            Ok((style, kind)) => Slot {
                column,
                style,
                kind,
            },
            Err(cell) => Slot {
                column,
                style: cell.get_style(),
                kind: Kind::Boxed(Box::new(cell)),
            },
        }
    }

    fn unpacked(&self) -> Result<Cell, &Cell> {
        let s = self.style;
        Ok(match &self.kind {
            Kind::Empty => Cell::EmptyCell { s },
            Kind::Boolean(v) => Cell::BooleanCell { v: *v, s },
            Kind::Number(v) => Cell::NumberCell { v: *v, s },
            Kind::Error(ei) => Cell::ErrorCell { ei: ei.clone(), s },
            Kind::SharedString(si) => Cell::SharedString { si: *si, s },
            Kind::FormulaUnevaluated { f } => Cell::CellFormula {
                f: *f,
                s,
                v: FormulaValue::Unevaluated,
            },
            Kind::FormulaBoolean { f, v } => Cell::CellFormula {
                f: *f,
                s,
                v: FormulaValue::Boolean(*v),
            },
            Kind::FormulaNumber { f, v } => Cell::CellFormula {
                f: *f,
                s,
                v: FormulaValue::Number(*v),
            },
            Kind::Boxed(cell) => return Err(cell),
        })
    }

    #[inline]
    pub(super) fn cell(&self) -> Cow<'_, Cell> {
        match self.unpacked() {
            Ok(cell) => Cow::Owned(cell),
            Err(cell) => Cow::Borrowed(cell),
        }
    }

    pub(super) fn into_cell(self) -> Cell {
        match self.kind {
            Kind::Boxed(cell) => *cell,
            _ => self.cell().into_owned(),
        }
    }

    pub(super) fn replace(&mut self, cell: Cell) -> Cell {
        let old = self.take();
        self.put(cell);
        old
    }

    fn take(&mut self) -> Cell {
        match &mut self.kind {
            Kind::Boxed(cell) => std::mem::take(&mut **cell),
            _ => self.cell().into_owned(),
        }
    }

    fn put(&mut self, cell: Cell) {
        match pack(cell) {
            Ok((style, kind)) => {
                self.style = style;
                self.kind = kind;
            }
            Err(cell) => {
                self.style = cell.get_style();
                match &mut self.kind {
                    Kind::Boxed(held) => **held = cell,
                    kind => *kind = Kind::Boxed(Box::new(cell)),
                }
            }
        }
    }

    pub(super) fn edit(&mut self) -> CellMut<'_> {
        let cell = self.take();
        CellMut { slot: self, cell }
    }
}

pub struct CellMut<'a> {
    slot: &'a mut Slot,
    cell: Cell,
}

impl Deref for CellMut<'_> {
    type Target = Cell;

    fn deref(&self) -> &Cell {
        &self.cell
    }
}

impl DerefMut for CellMut<'_> {
    fn deref_mut(&mut self) -> &mut Cell {
        &mut self.cell
    }
}

impl Drop for CellMut<'_> {
    fn drop(&mut self) {
        self.slot.put(std::mem::take(&mut self.cell));
    }
}

impl std::fmt::Debug for CellMut<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.cell, formatter)
    }
}
