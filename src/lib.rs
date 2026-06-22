use {
    lazy_lru::LruCache,
    reed_solomon_erasure::galois_8::ReedSolomon,
    std::sync::{Arc, OnceLock, RwLock},
};

pub const CONSTELLATION_DATA_PSHREDS: usize = 64;
pub const CONSTELLATION_PARITY_PSHREDS: usize = 192;
pub const CONSTELLATION_ATTESTERS: usize = 256;
pub const DEFAULT_PSHRED_PAYLOAD_SIZE: usize = 1_200;

type CacheEntry = Arc<OnceLock<Result<Arc<ReedSolomon>, reed_solomon_erasure::Error>>>;

pub struct ReedSolomonCache(RwLock<LruCache<(usize, usize), CacheEntry>>);

impl ReedSolomonCache {
    const CAPACITY: usize = 4 * CONSTELLATION_DATA_PSHREDS;

    pub fn get(
        &self,
        data_shards: usize,
        parity_shards: usize,
    ) -> Result<Arc<ReedSolomon>, reed_solomon_erasure::Error> {
        let key = (data_shards, parity_shards);
        let entry = self.0.read().unwrap().get(&key).cloned();
        let entry = entry.unwrap_or_else(|| {
            let mut cache = self.0.write().unwrap();
            cache.get(&key).cloned().unwrap_or_else(|| {
                let entry = CacheEntry::default();
                cache.put(key, Arc::clone(&entry));
                entry
            })
        });
        entry
            .get_or_init(|| ReedSolomon::new(data_shards, parity_shards).map(Arc::new))
            .clone()
    }
}

impl Default for ReedSolomonCache {
    fn default() -> Self {
        Self(RwLock::new(LruCache::new(Self::CAPACITY)))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EncoderParams {
    pub data_pshreds: usize,
    pub parity_pshreds: usize,
    pub pshred_payload_size: usize,
}

impl EncoderParams {
    pub const CONSTELLATION: Self = Self {
        data_pshreds: CONSTELLATION_DATA_PSHREDS,
        parity_pshreds: CONSTELLATION_PARITY_PSHREDS,
        pshred_payload_size: DEFAULT_PSHRED_PAYLOAD_SIZE,
    };

    pub const AGAVE_FEC: Self = Self {
        data_pshreds: 32,
        parity_pshreds: 32,
        pshred_payload_size: DEFAULT_PSHRED_PAYLOAD_SIZE,
    };

    pub const fn total_pshreds(self) -> usize {
        self.data_pshreds + self.parity_pshreds
    }

    pub const fn max_pslice_size(self) -> usize {
        self.data_pshreds * self.pshred_payload_size
    }

    fn validate(self) -> Result<(), Error> {
        if self.data_pshreds == 0 || self.parity_pshreds == 0 {
            return Err(Error::InvalidParams(
                "data and parity counts must be non-zero",
            ));
        }
        if self.total_pshreds() > 256 {
            return Err(Error::InvalidParams(
                "galois_8 supports at most 256 total shards",
            ));
        }
        if self.pshred_payload_size == 0 {
            return Err(Error::InvalidParams("pshred payload size must be non-zero"));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum Error {
    InvalidParams(&'static str),
    PsliceTooLarge {
        actual: usize,
        maximum: usize,
    },
    WrongPshredCount {
        actual: usize,
        expected: usize,
    },
    WrongPshredSize {
        index: usize,
        actual: usize,
        expected: usize,
    },
    OriginalLengthTooLarge {
        actual: usize,
        capacity: usize,
    },
    ReedSolomon(reed_solomon_erasure::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidParams(message) => f.write_str(message),
            Self::PsliceTooLarge { actual, maximum } => {
                write!(f, "pslice is {actual} bytes; maximum is {maximum}")
            }
            Self::WrongPshredCount { actual, expected } => {
                write!(f, "got {actual} pshreds; expected {expected}")
            }
            Self::WrongPshredSize {
                index,
                actual,
                expected,
            } => {
                write!(f, "pshred {index} is {actual} bytes; expected {expected}")
            }
            Self::OriginalLengthTooLarge { actual, capacity } => {
                write!(f, "decoded length {actual} exceeds capacity {capacity}")
            }
            Self::ReedSolomon(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<reed_solomon_erasure::Error> for Error {
    fn from(value: reed_solomon_erasure::Error) -> Self {
        Self::ReedSolomon(value)
    }
}

#[derive(Debug)]
pub struct EncodedPslice {
    pub original_len: usize,
    pub pshreds: Vec<Vec<u8>>,
}

pub struct ConstellationEncoder<'a> {
    params: EncoderParams,
    cache: &'a ReedSolomonCache,
}

impl<'a> ConstellationEncoder<'a> {
    pub fn new(params: EncoderParams, cache: &'a ReedSolomonCache) -> Result<Self, Error> {
        params.validate()?;
        cache.get(params.data_pshreds, params.parity_pshreds)?;
        Ok(Self { params, cache })
    }

    pub const fn params(&self) -> EncoderParams {
        self.params
    }

    pub fn encode(&self, pslice: &[u8]) -> Result<EncodedPslice, Error> {
        let maximum = self.params.max_pslice_size();
        if pslice.len() > maximum {
            return Err(Error::PsliceTooLarge {
                actual: pslice.len(),
                maximum,
            });
        }

        let mut pshreds =
            vec![vec![0; self.params.pshred_payload_size]; self.params.total_pshreds()];
        for (source, target) in pslice
            .chunks(self.params.pshred_payload_size)
            .zip(&mut pshreds[..self.params.data_pshreds])
        {
            target[..source.len()].copy_from_slice(source);
        }
        self.cache
            .get(self.params.data_pshreds, self.params.parity_pshreds)?
            .encode(&mut pshreds)?;
        Ok(EncodedPslice {
            original_len: pslice.len(),
            pshreds,
        })
    }

    pub fn decode(
        &self,
        original_len: usize,
        mut pshreds: Vec<Option<Vec<u8>>>,
    ) -> Result<Vec<u8>, Error> {
        if pshreds.len() != self.params.total_pshreds() {
            return Err(Error::WrongPshredCount {
                actual: pshreds.len(),
                expected: self.params.total_pshreds(),
            });
        }
        for (index, pshred) in pshreds.iter().enumerate() {
            if let Some(pshred) = pshred
                && pshred.len() != self.params.pshred_payload_size
            {
                return Err(Error::WrongPshredSize {
                    index,
                    actual: pshred.len(),
                    expected: self.params.pshred_payload_size,
                });
            }
        }
        let capacity = self.params.max_pslice_size();
        if original_len > capacity {
            return Err(Error::OriginalLengthTooLarge {
                actual: original_len,
                capacity,
            });
        }

        self.cache
            .get(self.params.data_pshreds, self.params.parity_pshreds)?
            .reconstruct_data(&mut pshreds)?;
        let mut pslice = Vec::with_capacity(capacity);
        for pshred in pshreds.into_iter().take(self.params.data_pshreds) {
            pslice.extend_from_slice(&pshred.expect("reconstruct_data restored every data shard"));
        }
        pslice.truncate(original_len);
        Ok(pslice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_data(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| (i.wrapping_mul(31) ^ (i >> 3)) as u8)
            .collect()
    }

    fn roundtrip(params: EncoderParams, missing: impl IntoIterator<Item = usize>) {
        let cache = ReedSolomonCache::default();
        let encoder = ConstellationEncoder::new(params, &cache).unwrap();
        let original = test_data(params.max_pslice_size() - 17);
        let encoded = encoder.encode(&original).unwrap();
        let mut received: Vec<_> = encoded.pshreds.into_iter().map(Some).collect();
        for index in missing {
            received[index] = None;
        }
        assert_eq!(
            encoder.decode(encoded.original_len, received).unwrap(),
            original
        );
    }

    #[test]
    fn constellation_roundtrip_with_maximum_attester_loss() {
        roundtrip(
            EncoderParams::CONSTELLATION,
            0..CONSTELLATION_PARITY_PSHREDS,
        );
    }

    #[test]
    fn constellation_roundtrip_with_mixed_attester_loss() {
        roundtrip(EncoderParams::CONSTELLATION, (0..192).map(|i| i * 7 % 256));
    }

    #[test]
    fn agave_geometry_roundtrip() {
        roundtrip(EncoderParams::AGAVE_FEC, (0..32).map(|i| i * 5 % 64));
    }

    #[test]
    fn rejects_one_more_loss_than_parity() {
        let cache = ReedSolomonCache::default();
        let encoder = ConstellationEncoder::new(EncoderParams::CONSTELLATION, &cache).unwrap();
        let encoded = encoder.encode(&test_data(32_000)).unwrap();
        let mut received: Vec<_> = encoded.pshreds.into_iter().map(Some).collect();
        received
            .iter_mut()
            .take(193)
            .for_each(|shred| *shred = None);
        assert!(encoder.decode(encoded.original_len, received).is_err());
    }
}
