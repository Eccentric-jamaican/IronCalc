use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, Hasher, RandomState};

#[derive(Default)]
struct AlreadyHashed(u64);

impl Hasher for AlreadyHashed {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(*byte);
        }
    }

    fn write_u64(&mut self, hash: u64) {
        self.0 = hash;
    }
}

type ByHash<T> = HashMap<u64, T, BuildHasherDefault<AlreadyHashed>>;

#[derive(Clone, Debug)]
pub(crate) struct StringIndex<S = RandomState> {
    hasher: S,
    first: ByHash<u32>,
    more: ByHash<Vec<u32>>,
}

impl StringIndex {
    pub(crate) fn new(strings: &[String]) -> Self {
        StringIndex::with_hasher(strings, RandomState::new())
    }
}

impl Default for StringIndex {
    fn default() -> Self {
        StringIndex::new(&[])
    }
}

impl<S: BuildHasher> StringIndex<S> {
    pub(crate) fn with_hasher(strings: &[String], hasher: S) -> Self {
        let mut index = StringIndex {
            hasher,
            first: ByHash::default(),
            more: ByHash::default(),
        };
        index.first.reserve(strings.len());
        for place in 0..strings.len() {
            index.insert(strings, place);
        }
        index
    }

    pub(crate) fn get(&self, strings: &[String], value: &str) -> Option<usize> {
        let hash = self.hasher.hash_one(value);
        let holds = |place: &u32| strings.get(*place as usize).map(String::as_str) == Some(value);
        if let Some(place) = self.first.get(&hash).filter(|place| holds(place)) {
            return Some(*place as usize);
        }
        self.more
            .get(&hash)?
            .iter()
            .find(|place| holds(place))
            .map(|place| *place as usize)
    }

    pub(crate) fn insert(&mut self, strings: &[String], place: usize) {
        let Some(value) = strings.get(place) else {
            return;
        };
        let Ok(place) = u32::try_from(place) else {
            return;
        };
        let hash = self.hasher.hash_one(value);
        let holds = |other: &u32| strings.get(*other as usize) == Some(value);
        match self.first.get_mut(&hash) {
            None => {
                self.first.insert(hash, place);
            }
            Some(other) if holds(other) => *other = place,
            Some(_) => {
                let others = self.more.entry(hash).or_default();
                match others.iter_mut().find(|other| holds(other)) {
                    Some(other) => *other = place,
                    None => others.push(place),
                }
            }
        }
    }
}
