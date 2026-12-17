use fastbloom::BloomFilter;
use std::hash::Hash;


// =============================================================================
// Configuration and utilities
// =============================================================================

/// Temporary Bloom-filter sizes.
///
/// These values are placeholders for the initial prototype. They should later be
/// supplied through the graph/builder configuration and calculated from the
/// expected number of items and the desired false-positive rate.
pub(crate) const XOR_BLOOM_FILTER_BITS: [usize; 5] = [256, 512, 1024, 2048, 4096];

pub(crate) const CONNECTION_BLOOM_FILTER_BITS: [usize; 5] = [256, 512, 1024, 2048, 4096]; // [ 1024, 2048, 4096 , 8192, 16384]

pub(crate) const NODE_BLOOM_FILTER_BITS: [usize; 5] = [256, 512, 1024, 2048, 4096];

pub(crate) const BLOOM_SEEDS: [u128; 5] = [
    0x9E3779B97F4A7C15,
    0xBF58476D1CE4E5B9,
    0x94D049BB133111EB,
    0xD6E8FEB86659FD93,
    0xA0761D6478BD642F,
];


#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EnumLayers {
    #[default]
    One,
    Two,
    Three,
    Four,
    Five,
}

impl EnumLayers {
    pub const fn count(self) -> usize {
        match self {
            Self::One => 1,
            Self::Two => 2,
            Self::Three => 3,
            Self::Four => 4,
            Self::Five => 5,
        }
    }
}

#[derive(Debug)]
pub struct Bloom {
    layer: EnumLayers,

    first_layer: BloomFilter,
    second_layer: Option<BloomFilter>,
    third_layer: Option<BloomFilter>,
    fourth_layer: Option<BloomFilter>,
    fifth_layer: Option<BloomFilter>,
}

impl Bloom {
    pub fn new(
        bits: [usize; 5],
        expected_items: usize,
        layer: EnumLayers,
    ) -> Self {
        let create = |index: usize| {
            BloomFilter::with_num_bits(bits[index])
                .seed(&BLOOM_SEEDS[index])
                .expected_items(expected_items)
        };

        Self {
            layer,
            first_layer: create(0),
            second_layer: (layer.count() >= 2)
                .then(|| create(1)),
            third_layer: (layer.count() >= 3)
                .then(|| create(2)),
            fourth_layer: (layer.count() >= 4)
                .then(|| create(3)),
            fifth_layer: (layer.count() >= 5)
                .then(|| create(4)),
        }
    }

    #[inline]
    pub fn layer(&self) -> EnumLayers {
        self.layer
    }

    #[inline]
    pub fn insert<T: Hash + ?Sized>(
        &mut self,
        value: &T,
    ) -> bool {
        let mut possibly_present =
            self.first_layer.insert(value);

        if let Some(filter) = &mut self.second_layer {
            possibly_present &= filter.insert(value);
        }

        if let Some(filter) = &mut self.third_layer {
            possibly_present &= filter.insert(value);
        }

        if let Some(filter) = &mut self.fourth_layer {
            possibly_present &= filter.insert(value);
        }

        if let Some(filter) = &mut self.fifth_layer {
            possibly_present &= filter.insert(value);
        }

        possibly_present
    }

    #[inline]
    pub fn insert_all<'a, T, I>(
        &mut self,
        values: I,
    )
    where
        T: Hash + 'a,
        I: IntoIterator<Item = &'a T>,
    {
        // Materializza i riferimenti una sola volta
        // per riutilizzarli su tutti i livelli.
        let values: Vec<&T> =
            values.into_iter().collect();

        self.first_layer.insert_all(values.iter().copied());

        if let Some(filter) = &mut self.second_layer {
            filter.insert_all(values.iter().copied());
        }

        if let Some(filter) = &mut self.third_layer {
            filter.insert_all(values.iter().copied());
        }

        if let Some(filter) = &mut self.fourth_layer {
            filter.insert_all(values.iter().copied());
        }

        if let Some(filter) = &mut self.fifth_layer {
            filter.insert_all(values.iter().copied());
        }
    }

    #[inline]
    pub fn contains<T: Hash + ?Sized>(
        &self,
        value: &T,
    ) -> bool {
        if !self.first_layer.contains(value) {
            return false;
        }

        if let Some(filter) = &self.second_layer {
            if !filter.contains(value) {
                return false;
            }
        }

        if let Some(filter) = &self.third_layer {
            if !filter.contains(value) {
                return false;
            }
        }

        if let Some(filter) = &self.fourth_layer {
            if !filter.contains(value) {
                return false;
            }
        }

        if let Some(filter) = &self.fifth_layer {
            if !filter.contains(value) {
                return false;
            }
        }

        true
    }

    pub fn clear(&mut self) {
        self.first_layer.clear();

        if let Some(filter) = &mut self.second_layer {
            filter.clear();
        }

        if let Some(filter) = &mut self.third_layer {
            filter.clear();
        }

        if let Some(filter) = &mut self.fourth_layer {
            filter.clear();
        }

        if let Some(filter) = &mut self.fifth_layer {
            filter.clear();
        }
    }
}





