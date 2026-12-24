use super::model::{Document, cell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use unicode_normalization::UnicodeNormalization;

/// Records that agree on the compared fields. The earliest stays; nothing in the data
/// says which of two identical QSOs is the better one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateGroup {
    pub original: usize,
    pub duplicates: Vec<usize>,
}

impl Document {
    /// Groups of records matching on every one of `fields`, ignoring case and how an accent
    /// is encoded. An absent
    /// field equals an empty one. No fields means no groups, not one enormous one.
    pub fn duplicate_groups(&self, fields: &[&str]) -> Vec<DuplicateGroup> {
        if fields.is_empty() {
            return Vec::new();
        }
        // Keyed on the list of values, not a joined string: any separator could appear
        // inside a COMMENT and make two different QSOs collide.
        let mut first_seen: HashMap<Vec<String>, usize> = HashMap::new();
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut order = Vec::new();

        for (row, record) in self.records.iter().enumerate() {
            let value = |f: &&str| cell(record, f).to_uppercase().nfc().collect();
            let key = fields.iter().map(value).collect();
            let original = *first_seen.entry(key).or_insert(row);
            if original != row {
                let duplicates = groups.entry(original).or_default();
                if duplicates.is_empty() {
                    order.push(original);
                }
                duplicates.push(row);
            }
        }
        order
            .into_iter()
            .map(|original| DuplicateGroup {
                original,
                duplicates: groups.remove(&original).unwrap_or_default(),
            })
            .collect()
    }

    /// Every row that removing duplicates would delete.
    pub fn duplicate_rows(&self, fields: &[&str]) -> BTreeSet<usize> {
        self.duplicate_groups(fields).into_iter().flat_map(|g| g.duplicates).collect()
    }
}
