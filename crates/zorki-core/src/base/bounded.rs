use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Deserialize, DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};

pub(crate) const LIMIT_ERROR: &str = "baseline record limit exceeded";

pub(crate) fn vector<'de, D, T, const LIMIT: usize>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct List<T, const LIMIT: usize>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const LIMIT: usize> Visitor<'de> for List<T, LIMIT> {
        type Value = Vec<T>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("a bounded list")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            struct Item<T>(bool, PhantomData<T>);
            impl<'de, T: Deserialize<'de>> DeserializeSeed<'de> for Item<T> {
                type Value = T;

                fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<T, D::Error> {
                    if self.0 {
                        T::deserialize(deserializer)
                    } else {
                        Err(D::Error::custom(LIMIT_ERROR))
                    }
                }
            }

            let mut list = Vec::new();
            while let Some(item) = seq.next_element_seed(Item(list.len() < LIMIT, PhantomData))? {
                list.push(item);
            }
            Ok(list)
        }
    }

    deserializer.deserialize_seq(List::<T, LIMIT>(PhantomData))
}

pub(crate) fn map<'de, D, K, V, const LIMIT: usize>(
    deserializer: D,
) -> Result<BTreeMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: Ord + Deserialize<'de>,
    V: Deserialize<'de>,
{
    struct Map<K, V, const LIMIT: usize>(PhantomData<(K, V)>);
    impl<'de, K, V, const LIMIT: usize> Visitor<'de> for Map<K, V, LIMIT>
    where
        K: Ord + Deserialize<'de>,
        V: Deserialize<'de>,
    {
        type Value = BTreeMap<K, V>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("a bounded map with unique keys")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut source: A) -> Result<Self::Value, A::Error> {
            let mut map = BTreeMap::new();
            while let Some(key) = source.next_key()? {
                if map.len() >= LIMIT {
                    return Err(A::Error::custom(LIMIT_ERROR));
                }
                let Entry::Vacant(entry) = map.entry(key) else {
                    return Err(A::Error::custom("duplicate baseline key"));
                };
                entry.insert(source.next_value()?);
            }
            Ok(map)
        }
    }

    deserializer.deserialize_map(Map::<K, V, LIMIT>(PhantomData))
}
