//! Player menu 0, owned by the gameplay tick. Slots 0..9 are reserved for
//! crafting and armour; only ordinary storage, the hotbar and offhand can change.
use super::packets::{self, Click, ClickKind, SimpleStack, PLAYER_MENU_SLOTS};
use crate::gameplay::GameMode;

const MAIN: std::ops::Range<usize> = 9..36;
const HOTBAR: std::ops::Range<usize> = 36..45;
const OFFHAND: usize = 45;
const STORAGE: std::ops::RangeInclusive<usize> = 9..=OFFHAND;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Inventory {
    pub selected: u8,
    slots: [Option<SimpleStack>; PLAYER_MENU_SLOTS],
    cursor: Option<SimpleStack>,
    state: i32,
    drag: Option<Drag>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Drag {
    kind: u8,
    slots: Vec<usize>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            selected: 0,
            slots: [None; PLAYER_MENU_SLOTS],
            cursor: None,
            state: packets::INITIAL_STATE_ID,
            drag: None,
        }
    }
}

fn menu_slot(index: u8) -> Option<usize> {
    match index {
        0..=8 => Some(HOTBAR.start + index as usize),
        9..=35 => Some(index as usize),
        40 => Some(OFFHAND),
        _ => None,
    }
}

/// Move up to `limit` items between two compatible stacks. A zero count is
/// never stored. All block items admitted by the current bindings stack to 64.
fn transfer(from: &mut Option<SimpleStack>, to: &mut Option<SimpleStack>, limit: u8) {
    let Some(source) = *from else { return };
    if to.is_some_and(|s| s.item != source.item) {
        return;
    }
    let count = to.map_or(0, |s| s.count);
    let moved = source.count.min(limit).min(64 - count);
    if moved == 0 {
        return;
    }
    *to = Some(SimpleStack {
        item: source.item,
        count: count + moved,
    });
    *from = (source.count > moved).then_some(SimpleStack {
        count: source.count - moved,
        ..source
    });
}

impl Inventory {
    pub fn content(&self) -> Vec<u8> {
        packets::encode_content(self.state, &self.slots, self.cursor)
    }

    fn advance(&mut self) {
        self.state = (self.state + 1) & 0x7fff;
        self.drag = None;
    }

    pub fn get(&self, index: u8) -> Option<SimpleStack> {
        self.slots[menu_slot(index)?]
    }

    pub fn set(&mut self, index: u8, stack: Option<SimpleStack>) {
        if let Some(slot) = menu_slot(index) {
            self.slots[slot] = stack;
            self.drag = None;
        }
    }

    pub fn hand(&self, hand: u8) -> u8 {
        if hand == 0 {
            self.selected
        } else {
            40
        }
    }

    pub fn swap_hands(&mut self) {
        self.slots
            .swap(HOTBAR.start + self.selected as usize, OFFHAND);
        self.advance();
    }

    pub fn take(&mut self, index: u8, count: u8) -> Option<SimpleStack> {
        let mut taken = None;
        transfer(&mut self.slots[menu_slot(index)?], &mut taken, count);
        if taken.is_some() {
            self.drag = None;
        }
        taken
    }

    fn distribute(
        &mut self,
        stack: &mut Option<SimpleStack>,
        slots: impl Iterator<Item = usize> + Clone,
    ) {
        for occupied in [true, false] {
            for i in slots.clone() {
                if stack.is_none() {
                    return;
                }
                if self.slots[i].is_some() == occupied {
                    transfer(stack, &mut self.slots[i], 64);
                }
            }
        }
    }

    /// Returns the amount accepted. Automatic pickup merges into the selected
    /// hand and an existing offhand stack before using normal storage.
    pub fn insert(&mut self, stack: SimpleStack) -> u8 {
        let mut rest = Some(stack);
        for i in [HOTBAR.start + self.selected as usize, OFFHAND] {
            if self.slots[i].is_some() {
                transfer(&mut rest, &mut self.slots[i], 64);
            }
        }
        self.distribute(&mut rest, HOTBAR.chain(MAIN));
        let accepted = stack.count - rest.map_or(0, |s| s.count);
        if accepted != 0 {
            self.advance();
        }
        accepted
    }

    pub fn close(&mut self) {
        self.drag = None;
        if let Some(stack) = self.cursor.take() {
            let accepted = self.insert(stack);
            if accepted < stack.count {
                self.cursor = Some(SimpleStack {
                    count: stack.count - accepted,
                    ..stack
                });
            }
        }
    }

    /// Walk the cursor and every slot exactly once. A stack that cannot be
    /// published at the entity cap stays with the player through respawn.
    pub fn drop_on_death(&mut self, mut spawn: impl FnMut(SimpleStack) -> bool) {
        for slot in self.slots.iter_mut().chain([&mut self.cursor]) {
            if slot.is_some_and(&mut spawn) {
                *slot = None;
            }
        }
        self.selected = 0;
        self.advance();
    }

    pub fn clear(&mut self, filter: Option<u32>, limit: u32) -> u32 {
        let mut removed = 0;
        for slot in self.slots.iter_mut().chain([&mut self.cursor]) {
            let Some(stack) = slot else { continue };
            if filter.is_some_and(|id| stack.item != id) {
                continue;
            }
            if limit == 0 {
                removed += u32::from(stack.count);
                continue;
            }
            let count = (limit - removed).min(u32::from(stack.count));
            stack.count -= count as u8;
            removed += count;
            if stack.count == 0 {
                *slot = None;
            }
            if removed == limit {
                break;
            }
        }
        if limit > 0 && removed > 0 {
            self.advance();
        }
        removed
    }

    fn pickup(&mut self, i: usize, right: bool) {
        let slot = &mut self.slots[i];
        match (*slot, self.cursor) {
            (Some(stack), None) => {
                let count = if right {
                    stack.count.div_ceil(2)
                } else {
                    stack.count
                };
                transfer(slot, &mut self.cursor, count);
            }
            (Some(stack), Some(held)) if stack.item != held.item => {
                std::mem::swap(slot, &mut self.cursor)
            }
            _ => transfer(&mut self.cursor, slot, if right { 1 } else { 64 }),
        }
    }

    fn quick_move(&mut self, i: usize) {
        let mut stack = self.slots[i].take();
        if MAIN.contains(&i) {
            self.distribute(&mut stack, HOTBAR);
        } else if HOTBAR.contains(&i) {
            self.distribute(&mut stack, MAIN);
        } else {
            self.distribute(&mut stack, MAIN.chain(HOTBAR));
        }
        self.slots[i] = stack;
    }

    fn pickup_all(&mut self, reverse: bool) {
        for partial in [true, false] {
            for n in STORAGE {
                let i = if reverse { OFFHAND + MAIN.start - n } else { n };
                if self.slots[i].is_some_and(|s| (s.count < 64) == partial) {
                    transfer(&mut self.slots[i], &mut self.cursor, 64);
                }
            }
        }
    }

    fn quick_craft(&mut self, click: Click, creative: bool) {
        let Some(cursor) = self.cursor else {
            self.drag = None;
            return;
        };
        let kind = click.button >> 2;
        let drag = self.drag.take();
        if kind > 2 || (kind == 2 && !creative) {
            return;
        }
        match (click.button & 3, drag) {
            (0, _) if click.slot == -999 => {
                self.drag = Some(Drag {
                    kind,
                    slots: Vec::new(),
                })
            }
            (1, Some(mut drag)) if kind == drag.kind => {
                let i = click.slot as usize;
                if STORAGE.contains(&i)
                    && !drag.slots.contains(&i)
                    && (kind == 2 || drag.slots.len() < cursor.count as usize)
                    && self.slots[i].is_none_or(|s| s.item == cursor.item && s.count < 64)
                {
                    drag.slots.push(i);
                }
                self.drag = Some(drag);
            }
            (2, Some(drag))
                if click.slot == -999 && kind == drag.kind && !drag.slots.is_empty() =>
            {
                let amount = if kind == 0 {
                    cursor.count / drag.slots.len() as u8
                } else {
                    1
                };
                for i in drag.slots {
                    if kind == 2 {
                        self.slots[i] = Some(SimpleStack {
                            count: 64,
                            ..cursor
                        });
                    } else {
                        transfer(&mut self.cursor, &mut self.slots[i], amount);
                    }
                }
            }
            _ => {}
        }
    }

    /// A stale request receives a full correction without replaying a transfer.
    /// The state only advances when the slot or cursor contents actually change.
    pub fn click(&mut self, click: Click, mode: GameMode, can_drop: bool) -> Option<SimpleStack> {
        if click.window != 0 || click.state != self.state || mode == GameMode::Spectator {
            self.drag = None;
            return None;
        }
        if click.kind != ClickKind::QuickCraft {
            self.drag = None;
        }
        let before = (self.slots, self.cursor);
        let mut dropped = None;
        let i = click.slot as usize;
        let button = click.button;
        let creative = mode == GameMode::Creative;
        match click.kind {
            ClickKind::QuickCraft => self.quick_craft(click, creative),
            ClickKind::Pickup if click.slot == -999 && button <= 1 && can_drop => {
                transfer(
                    &mut self.cursor,
                    &mut dropped,
                    if button == 0 { 64 } else { 1 },
                );
            }
            _ if !STORAGE.contains(&i) => return None,
            ClickKind::Pickup if button <= 1 => self.pickup(i, button == 1),
            ClickKind::QuickMove if button <= 1 => self.quick_move(i),
            ClickKind::Swap if button <= 8 || button == 40 => {
                self.slots.swap(i, menu_slot(button).unwrap());
            }
            ClickKind::Clone if creative && button == 2 && self.cursor.is_none() => {
                self.cursor = self.slots[i].map(|s| SimpleStack { count: 64, ..s });
            }
            ClickKind::PickupAll
                if button <= 1 && self.cursor.is_some() && self.slots[i].is_none() =>
            {
                self.pickup_all(button == 1)
            }
            ClickKind::Throw if button <= 1 && can_drop && self.cursor.is_none() => {
                transfer(
                    &mut self.slots[i],
                    &mut dropped,
                    if button == 0 { 1 } else { 64 },
                );
            }
            _ => {}
        }
        if before != (self.slots, self.cursor) {
            self.advance();
        }
        dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::read_frame;
    use crate::protocol::ProtocolVersion;
    use crate::protocol_26_3::gameplay_tests::sample;
    use std::io::Cursor;

    fn diamond(count: u8) -> Option<SimpleStack> {
        Some(SimpleStack {
            item: bcore_registry::registry_id("ITEM", "minecraft:diamond_block").unwrap(),
            count,
        })
    }

    fn click(inv: &mut Inventory, slot: i16, button: u8, kind: ClickKind) {
        assert_eq!(
            inv.click(
                Click {
                    window: 0,
                    state: inv.state,
                    slot,
                    button,
                    kind
                },
                GameMode::Survival,
                false
            ),
            None
        );
    }

    #[test]
    fn menu_hotbar_offhand_and_carried_stack_equal_native_layout() {
        let mut inv = Inventory {
            state: 257,
            cursor: diamond(3),
            ..Inventory::default()
        };
        inv.set(9, diamond(4));
        inv.set(0, diamond(7));
        inv.set(40, diamond(1));
        let (id, body) = read_frame(&mut Cursor::new(inv.content())).unwrap();
        assert_eq!(id, 18);
        assert_eq!(body, sample(ProtocolVersion::V26_2, "content"));
    }

    #[test]
    fn splitting_merging_swapping_and_closing_conserve_items() {
        let mut inv = Inventory::default();
        inv.set(0, diamond(7));
        click(&mut inv, 36, 1, ClickKind::Pickup);
        assert_eq!((inv.get(0), inv.cursor), (diamond(3), diamond(4)));
        click(&mut inv, 9, 1, ClickKind::Pickup);
        assert_eq!((inv.get(9), inv.cursor), (diamond(1), diamond(3)));
        click(&mut inv, 9, 0, ClickKind::Pickup);
        click(&mut inv, 9, 0, ClickKind::QuickMove);
        assert_eq!(
            (inv.get(0), inv.cursor, inv.get(9)),
            (diamond(7), None, None)
        );
        click(&mut inv, 36, 40, ClickKind::Swap);
        assert_eq!((inv.get(0), inv.get(40)), (None, diamond(7)));
        inv.swap_hands();
        click(&mut inv, 36, 0, ClickKind::Pickup);
        inv.close();
        assert_eq!((inv.get(0), inv.cursor), (diamond(7), None));
        inv.set(9, diamond(63));
        click(&mut inv, 36, 0, ClickKind::Pickup);
        click(&mut inv, 9, 0, ClickKind::Pickup);
        assert_eq!((inv.get(9), inv.cursor), (diamond(64), diamond(6)));
    }

    #[test]
    fn stale_wrong_window_unsupported_slots_and_spectator_cannot_change_inventory() {
        let mut inv = Inventory::default();
        inv.set(0, diamond(7));
        let pick = Click {
            window: 0,
            state: 1,
            slot: 36,
            button: 0,
            kind: ClickKind::Pickup,
        };
        let before = inv.clone();
        for request in [
            Click { window: 2, ..pick },
            Click { state: 2, ..pick },
            Click { slot: 8, ..pick },
            Click { slot: 46, ..pick },
            Click { slot: -1, ..pick },
            Click { button: 3, ..pick },
            Click {
                kind: ClickKind::Clone,
                button: 2,
                ..pick
            },
        ] {
            inv.click(request, GameMode::Survival, true);
            assert_eq!(inv, before);
        }
        inv.click(pick, GameMode::Spectator, true);
        assert_eq!(inv, before);
        inv.click(pick, GameMode::Survival, true);
        inv.click(pick, GameMode::Survival, true);
        assert_eq!((inv.cursor, inv.state), (diamond(7), 2));
        inv.state = 32767;
        click(&mut inv, 9, 0, ClickKind::Pickup);
        assert_eq!(inv.state, 0);
    }

    #[test]
    fn drag_has_a_single_commit_and_pickup_all_respects_stack_limit() {
        let mut inv = Inventory {
            cursor: diamond(11),
            ..Inventory::default()
        };
        for (slot, button) in [(-999, 0), (9, 1), (9, 1), (10, 1), (36, 1)] {
            click(&mut inv, slot, button, ClickKind::QuickCraft);
            assert_eq!(inv.state, 1);
        }
        click(&mut inv, -999, 2, ClickKind::QuickCraft);
        assert_eq!(inv.state, 2);
        assert_eq!(
            (inv.get(9), inv.get(10), inv.get(0), inv.cursor),
            (diamond(3), diamond(3), diamond(3), diamond(2))
        );
        inv.set(1, diamond(64));
        click(&mut inv, 11, 0, ClickKind::PickupAll);
        assert_eq!(
            (inv.get(9), inv.get(10), inv.get(0), inv.get(1), inv.cursor),
            (None, None, None, diamond(11), diamond(64))
        );
    }

    #[test]
    fn insertion_is_partial_and_preserves_full_inventory_and_cursor() {
        let mut inv = Inventory::default();
        for i in 0..36 {
            inv.set(i, diamond(64));
        }
        inv.set(32, diamond(62));
        assert_eq!(inv.insert(diamond(7).unwrap()), 2);
        assert_eq!(inv.get(32), diamond(64));
        assert_eq!(inv.insert(diamond(7).unwrap()), 0);
        inv.cursor = diamond(5);
        inv.close();
        assert_eq!(inv.cursor, diamond(5));
        assert_eq!(inv.get(40), None);
    }
}
