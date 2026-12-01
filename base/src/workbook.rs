use std::vec::Vec;

use crate::{expressions::parser::DefinedNameS, types::*};

impl Workbook {
    pub fn get_worksheet_names(&self) -> Vec<String> {
        self.worksheets
            .iter()
            .map(|worksheet| worksheet.get_name())
            .collect()
    }
    pub fn get_worksheet_ids(&self) -> Vec<u32> {
        self.worksheets
            .iter()
            .map(|worksheet| worksheet.get_sheet_id())
            .collect()
    }

    pub fn worksheet(&self, worksheet_index: u32) -> Result<&Worksheet, String> {
        self.worksheets
            .get(worksheet_index as usize)
            .ok_or_else(|| "Invalid sheet index".to_string())
    }

    pub fn worksheet_mut(&mut self, worksheet_index: u32) -> Result<&mut Worksheet, String> {
        self.worksheets
            .get_mut(worksheet_index as usize)
            .ok_or_else(|| "Invalid sheet index".to_string())
    }

    /// Returns the a list of defined names in the workbook with their scope
    pub fn get_defined_names_with_scope(&self) -> Vec<DefinedNameS> {
        let sheet_id_index: Vec<u32> = self.worksheets.iter().map(|s| s.sheet_id).collect();

        // A name that belongs to a sheet the workbook no longer has is left
        // out: it is not a workbook-wide name.
        let defined_names = self
            .defined_names
            .iter()
            .filter_map(|dn| {
                let index = match dn.sheet_id {
                    Some(sheet_id) => {
                        Some(sheet_id_index.iter().position(|&x| x == sheet_id)? as u32)
                    }
                    None => None,
                };
                Some((dn.name.clone(), index, dn.formula.clone()))
            })
            .collect::<Vec<_>>();
        defined_names
    }
}
