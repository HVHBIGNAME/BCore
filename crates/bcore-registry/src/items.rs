//! Gameplay keeps the 776 item identities. Entries unique to 777 follow them
//! in 777 registry order. The wire and persisted NBT never use these extra IDs.
use std::collections::HashMap;
use std::sync::OnceLock;

struct Items {
    names: HashMap<&'static str, u32>,
    native: Vec<u32>,
    gameplay: Vec<u32>,
}

fn items() -> &'static Items {
    static ITEMS: OnceLock<Items> = OnceLock::new();
    ITEMS.get_or_init(|| {
        let old = &crate::vanilla().registries["ITEM"];
        let new = &crate::vanilla_26_3().registries["ITEM"];
        let mut names: HashMap<_, _> = old.iter().map(|e| (e.key.as_str(), e.id)).collect();
        assert_eq!(names.len(), old.len());
        let mut native = vec![u32::MAX; new.len()];
        let mut gameplay = Vec::with_capacity(new.len());
        for entry in new {
            let next = names.len() as u32;
            let id = *names.entry(entry.key.as_str()).or_insert(next);
            let slot = &mut native[id as usize];
            assert_eq!(*slot, u32::MAX, "duplicate 26.3 item {}", entry.key);
            *slot = entry.id;
            gameplay.push(id);
        }
        assert_eq!(names.len(), new.len(), "missing legacy item in 26.3");
        Items {
            names,
            native,
            gameplay,
        }
    })
}

pub fn gameplay_item_id(name: &str) -> Option<u32> {
    items().names.get(name).copied()
}

pub fn remap_gameplay_item_to_26_3(id: u32) -> Option<u32> {
    items().native.get(id as usize).copied()
}

pub fn remap_26_3_item_to_gameplay(id: u32) -> Option<u32> {
    items().gameplay.get(id as usize).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{registry_key, remap_item_26_2_to_26_3, remap_item_26_3_to_26_2};

    #[test]
    fn every_item_round_trips_by_key_without_granting_legacy_ids_to_new_items() {
        let mut next = 1537;
        let mut moved = 0;
        for entry in &crate::vanilla_26_3().registries["ITEM"] {
            let id = remap_26_3_item_to_gameplay(entry.id).unwrap();
            assert_eq!(gameplay_item_id(&entry.key), Some(id));
            assert_eq!(remap_gameplay_item_to_26_3(id), Some(entry.id));
            if id < 1537 {
                assert_eq!(registry_key("ITEM", id), Some(entry.key.as_str()));
                assert_eq!(remap_item_26_2_to_26_3(id), Some(entry.id));
                assert_eq!(remap_item_26_3_to_26_2(entry.id), Some(id));
                moved += usize::from(id != entry.id);
            } else {
                assert_eq!(id, next);
                next += 1;
                assert_eq!(remap_item_26_2_to_26_3(id), None);
                assert_eq!(remap_item_26_3_to_26_2(entry.id), None);
            }
        }
        assert_eq!((next, moved), (1658, 1465));
        for id in [next, u32::MAX] {
            assert_eq!(remap_gameplay_item_to_26_3(id), None);
            assert_eq!(remap_26_3_item_to_gameplay(id), None);
        }
        assert_eq!(gameplay_item_id("minecraft:missing"), None);
    }
}
