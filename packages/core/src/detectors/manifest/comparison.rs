use std::collections::HashMap;
use std::hash::Hash;

use crate::base::SkillId;
use crate::evidence::Comparison;

pub(crate) fn compare<K: Eq + Hash>(
    name: &str,
    skills: &[SkillId],
    mut body_key: impl FnMut(&SkillId) -> Option<K>,
) -> Comparison {
    let mut variants = Vec::<Vec<SkillId>>::new();
    let mut unknown = Vec::new();
    let mut by_fingerprint = HashMap::new();
    for id in skills {
        if let Some(key) = body_key(id) {
            let index = *by_fingerprint.entry(key).or_insert_with(|| {
                variants.push(Vec::new());
                variants.len() - 1
            });
            variants[index].push(id.clone());
        } else {
            unknown.push(id.clone());
        }
    }
    Comparison {
        name: name.to_owned(),
        variants,
        unknown,
    }
}
