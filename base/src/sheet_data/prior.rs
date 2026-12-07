use std::collections::HashMap;
use std::num::NonZeroUsize;

use bitcode::__private::{Buffer, Decoder, Encoder, Result, View};
use bitcode::{Decode, Encode};

use crate::types::Cell;

#[derive(Debug, Default, PartialEq)]
pub struct PriorCells {
    pub cells: HashMap<(i32, i32), Option<Cell>>,
    pub moved: bool,
}

#[derive(Debug, Default)]
pub(super) struct Prior(pub(super) Option<Box<PriorCells>>);

impl Clone for Prior {
    fn clone(&self) -> Self {
        Prior(None)
    }
}

#[derive(Encode, Decode)]
struct Nothing;

#[derive(Default)]
pub struct PriorEncoder(<Nothing as Encode>::Encoder);

impl Buffer for PriorEncoder {
    fn collect_into(&mut self, out: &mut Vec<u8>) {
        self.0.collect_into(out);
    }

    fn reserve(&mut self, additional: NonZeroUsize) {
        self.0.reserve(additional);
    }
}

impl Encoder<Prior> for PriorEncoder {
    fn encode(&mut self, _: &Prior) {
        self.0.encode(&Nothing);
    }
}

impl Encode for Prior {
    type Encoder = PriorEncoder;
}

#[derive(Default)]
pub struct PriorDecoder<'a>(<Nothing as Decode<'a>>::Decoder);

impl<'a> View<'a> for PriorDecoder<'a> {
    fn populate(&mut self, input: &mut &'a [u8], length: usize) -> Result<()> {
        self.0.populate(input, length)
    }
}

impl<'a> Decoder<'a, Prior> for PriorDecoder<'a> {
    fn decode(&mut self) -> Prior {
        let Nothing = self.0.decode();
        Prior(None)
    }
}

impl<'a> Decode<'a> for Prior {
    type Decoder = PriorDecoder<'a>;
}
