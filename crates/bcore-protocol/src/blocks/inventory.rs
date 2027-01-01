//! Tick-owned player slots and the active window. A chest view is an immutable
//! snapshot; only the gameplay owner can publish a transfer to the Level.
use std::sync::Arc;

use bcore_worldgen::generation::ChestLayout;
use bcore_worldgen::loot::ItemStack;

use super::packets::{self, Click, ClickKind, PLAYER_MENU_SLOTS};
use super::stack::Slot;
use crate::gameplay::GameMode;

const MAIN: std::ops::Range<usize> = 9..36;
const HOTBAR: std::ops::Range<usize> = 36..45;
const OFFHAND: usize = 45;
const STORAGE_SLOTS: usize = OFFHAND - MAIN.start;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChestView {
    pub layout: ChestLayout,
    pub window: i32,
    pub epoch: u64,
    pub spectator: bool,
    pub slots: Arc<[Slot]>,
    state: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Inventory {
    pub selected: u8,
    slots: [Slot; PLAYER_MENU_SLOTS],
    cursor: Slot,
    state: i32,
    drag: Option<Drag>,
    chest: Option<ChestView>,
    counter: i32,
    dirty: bool,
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
            slots: std::array::from_fn(|_| None),
            cursor: None,
            state: packets::INITIAL_STATE_ID,
            drag: None,
            chest: None,
            counter: 0,
            dirty: false,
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

fn transfer(from: &mut Slot, to: &mut Slot, limit: i32) {
    let Some(source) = from.as_ref() else { return };
    if to
        .as_ref()
        .is_some_and(|s| !s.same_item_and_components(source))
    {
        return;
    }
    let count = to.as_ref().map_or(0, ItemStack::count);
    let moved = source
        .count()
        .min(limit)
        .min(source.max_stack_size() - count);
    if moved <= 0 {
        return;
    }
    *to = Some(source.with_count(count + moved));
    *from = (source.count() > moved).then(|| source.with_count(source.count() - moved));
}

fn distribute(slots: &mut [Slot], stack: &mut Slot, order: impl Iterator<Item = usize> + Clone) {
    for occupied in [true, false] {
        for i in order.clone() {
            if stack.is_none() {
                return;
            }
            if slots[i].is_some() == occupied {
                transfer(stack, &mut slots[i], i32::MAX);
            }
        }
    }
}

impl Inventory {
    /// Called only when a save can take ownership of this revision.
    pub(super) fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// A creative throw advances the profile RNG even when all slots stay put.
    pub(super) fn mark_profile_dirty(&mut self) {
        self.dirty = true;
    }

    pub(super) fn select(&mut self, slot: u8) {
        self.dirty |= self.selected != slot;
        self.selected = slot;
    }

    pub(super) fn cursor(&self) -> Option<&ItemStack> {
        self.cursor.as_ref()
    }

    pub(super) fn restore_cursor(&mut self, cursor: Slot) {
        self.cursor = cursor;
    }

    /// A save may occur while dragging or viewing a container. Only privately
    /// owned items cross the boundary. Merge the cursor as on a normal close.
    pub(super) fn detached(&self) -> Self {
        let mut snapshot = Self {
            selected: self.selected,
            slots: self.slots.clone(),
            cursor: self.cursor.clone(),
            ..Self::default()
        };
        snapshot.close();
        snapshot.state = packets::INITIAL_STATE_ID;
        snapshot.dirty = false;
        snapshot
    }

    pub fn chest(&self) -> Option<&ChestView> {
        self.chest.as_ref()
    }

    pub fn open_chest(
        &mut self,
        layout: ChestLayout,
        slots: Arc<[Slot]>,
        epoch: u64,
        spectator: bool,
    ) -> i32 {
        debug_assert!(self.chest.is_none());
        assert_eq!(slots.len(), layout.slot_count());
        self.drag = None;
        self.counter = self.counter % 100 + 1;
        self.chest = Some(ChestView {
            layout,
            window: self.counter,
            epoch,
            spectator,
            slots,
            state: packets::INITIAL_STATE_ID,
        });
        self.counter
    }

    pub fn update_chest(&mut self, slots: Arc<[Slot]>) {
        let view = self.chest.as_mut().expect("open window");
        assert_eq!(slots.len(), view.layout.slot_count());
        view.slots = slots;
        self.advance();
    }

    pub fn window(&self) -> i32 {
        self.chest().map_or(0, |view| view.window)
    }

    fn menu_state(&self) -> i32 {
        self.chest().map_or(self.state, |view| view.state)
    }

    fn visible(&self) -> impl Iterator<Item = &Slot> {
        let (prefix, player) = match self.chest() {
            Some(view) => (&view.slots[..], &self.slots[MAIN.start..OFFHAND]),
            None => (&[][..], &self.slots[..]),
        };
        prefix.iter().chain(player)
    }

    pub fn content(&self) -> Vec<u8> {
        packets::menu_content(
            self.window(),
            self.menu_state(),
            self.visible(),
            self.cursor.as_ref(),
        )
    }

    /// The offhand is outside both chest layouts. Send it separately when
    /// publishing inventory changes from pickup or commands.
    pub fn sync_player_slots(&self, player: &crate::shared::PlayerHandle) {
        let mut frames = self.content();
        if self.chest.is_some() {
            frames.extend(packets::inventory_slot(40, self.get(40)));
        }
        player.outbox.push(&frames);
    }

    fn advance(&mut self) {
        let state = match &mut self.chest {
            Some(view) => &mut view.state,
            None => &mut self.state,
        };
        *state = (*state + 1) & 0x7fff;
        self.drag = None;
    }

    pub fn get(&self, index: u8) -> Option<&ItemStack> {
        self.slots[menu_slot(index)?].as_ref()
    }

    pub fn set(&mut self, index: u8, stack: Slot) {
        if let Some(slot) = menu_slot(index) {
            self.dirty |= self.slots[slot] != stack;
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
        self.dirty |= self.get(self.selected) != self.get(40);
        self.slots
            .swap(HOTBAR.start + self.selected as usize, OFFHAND);
        self.advance();
    }

    pub fn take(&mut self, index: u8, count: u8) -> Slot {
        let mut taken = None;
        transfer(&mut self.slots[menu_slot(index)?], &mut taken, count.into());
        if taken.is_some() {
            self.dirty = true;
            self.drag = None;
        }
        taken
    }

    /// Returns the amount accepted. Automatic pickup merges into the selected
    /// hand and an existing offhand stack before using normal storage.
    pub fn insert(&mut self, stack: ItemStack) -> u8 {
        let count = stack.count();
        let mut rest = Some(stack);
        for i in [HOTBAR.start + self.selected as usize, OFFHAND] {
            if self.slots[i].is_some() {
                transfer(&mut rest, &mut self.slots[i], i32::MAX);
            }
        }
        distribute(&mut self.slots, &mut rest, HOTBAR.chain(MAIN));
        let accepted = count - rest.as_ref().map_or(0, ItemStack::count);
        if accepted != 0 {
            self.dirty = true;
            self.advance();
        }
        accepted as u8
    }

    pub fn close(&mut self) {
        if self.chest.take().is_some() {
            self.advance();
        }
        self.drag = None;
        if let Some(stack) = self.cursor.take() {
            let accepted = i32::from(self.insert(stack.clone()));
            if accepted < stack.count() {
                self.cursor = Some(stack.with_count(stack.count() - accepted));
            }
        }
    }

    pub fn take_cursor(&mut self) -> Slot {
        let stack = self.cursor.take()?;
        self.dirty = true;
        self.advance();
        Some(stack)
    }

    /// Inventory.dropAll visits hotbar, main storage, then equipment. An
    /// unplaced cursor remainder is also owned by this player. Capacity
    /// failures leave the unpublished stack with the player through respawn.
    pub fn drop_on_death(&mut self, mut spawn: impl FnMut(ItemStack) -> bool) {
        for index in HOTBAR.chain(MAIN).chain([OFFHAND]) {
            let slot = &mut self.slots[index];
            let Some(stack) = slot.as_ref() else { continue };
            // Stored book enchantments have no effect until applied.
            let vanishes = stack
                .component("minecraft:enchantments")
                .is_some_and(|value| value.get("minecraft:vanishing_curse").is_some());
            if vanishes || spawn(stack.clone()) {
                *slot = None;
            }
        }
        if self.cursor.clone().is_some_and(spawn) {
            self.cursor = None;
        }
        // The selected hotbar index belongs to the old player until restoreFrom.
        self.drag = None;
        self.dirty = true;
        self.advance();
    }

    pub fn clear(&mut self, filter: Option<u32>, limit: u32) -> u32 {
        let mut removed = 0;
        for slot in self.slots.iter_mut().chain([&mut self.cursor]) {
            let Some(stack) = slot else { continue };
            if filter.is_some_and(|id| stack.gameplay_id() != id) {
                continue;
            }
            if limit == 0 {
                removed += stack.count() as u32;
                continue;
            }
            let count = (limit - removed).min(stack.count() as u32);
            removed += count;
            let left = stack.count() - count as i32;
            *slot = (left > 0).then(|| stack.with_count(left));
            if removed == limit {
                break;
            }
        }
        if limit > 0 && removed > 0 {
            self.dirty = true;
            self.advance();
        }
        removed
    }

    /// Predictions never supply stacks. Apply one intent to an isolated copy of
    /// the visible slots, with the offhand appended for number-key swaps only.
    pub fn click(&mut self, click: Click, mode: GameMode, can_drop: bool) -> Slot {
        if click.window != self.window()
            || click.state != self.menu_state()
            || mode == GameMode::Spectator
        {
            self.drag = None;
            return None;
        }
        let chest = self.chest().map_or(0, |view| view.slots.len());
        let mut slots: Vec<_> = self.visible().cloned().collect();
        if chest != 0 {
            slots.push(self.slots[OFFHAND].clone());
        }
        let mut menu = Menu {
            slots,
            cursor: self.cursor.clone(),
            drag: self.drag.take(),
            chest,
        };
        let dropped = menu.click(click, mode, can_drop);
        self.drag = menu.drag;
        let offset = if chest != 0 { chest } else { MAIN.start };
        let changed = self
            .chest()
            .is_some_and(|v| v.slots[..] != menu.slots[..chest]);
        if changed || self.slots[MAIN.start..] != menu.slots[offset..] || self.cursor != menu.cursor
        {
            self.slots[MAIN.start..].swap_with_slice(&mut menu.slots[offset..]);
            if changed {
                menu.slots.truncate(chest);
                self.chest.as_mut().expect("changed chest").slots = menu.slots.into();
            }
            self.cursor = menu.cursor;
            self.dirty = true;
            self.advance();
        }
        dropped
    }
}

struct Menu {
    slots: Vec<Slot>,
    cursor: Slot,
    drag: Option<Drag>,
    /// Number of container slots before player storage, zero in the player menu.
    chest: usize,
}

impl Menu {
    fn storage(&self) -> std::ops::Range<usize> {
        if self.chest != 0 {
            0..self.chest + STORAGE_SLOTS
        } else {
            MAIN.start..PLAYER_MENU_SLOTS
        }
    }

    fn pickup(&mut self, i: usize, right: bool) {
        let slot = &mut self.slots[i];
        match (slot.as_ref(), self.cursor.as_ref()) {
            (Some(stack), None) => {
                let count = if right {
                    (stack.count() + 1) / 2
                } else {
                    stack.count()
                };
                transfer(slot, &mut self.cursor, count);
            }
            (Some(stack), Some(held)) if !stack.same_item_and_components(held) => {
                std::mem::swap(slot, &mut self.cursor)
            }
            _ => transfer(&mut self.cursor, slot, if right { 1 } else { i32::MAX }),
        }
    }

    fn quick_move(&mut self, i: usize) {
        let mut stack = self.slots[i].take();
        if i < self.chest {
            let storage = self.chest..self.chest + STORAGE_SLOTS;
            distribute(&mut self.slots, &mut stack, storage.rev());
        } else if self.chest != 0 {
            distribute(&mut self.slots, &mut stack, 0..self.chest);
        } else if MAIN.contains(&i) {
            distribute(&mut self.slots, &mut stack, HOTBAR);
        } else if HOTBAR.contains(&i) {
            distribute(&mut self.slots, &mut stack, MAIN);
        } else {
            distribute(&mut self.slots, &mut stack, MAIN.chain(HOTBAR));
        }
        self.slots[i] = stack;
    }

    fn pickup_all(&mut self, reverse: bool) {
        for partial in [true, false] {
            let range = self.storage();
            for n in range.clone() {
                let i = if reverse {
                    range.end - 1 + range.start - n
                } else {
                    n
                };
                if self.slots[i]
                    .as_ref()
                    .is_some_and(|s| (s.count() < s.max_stack_size()) == partial)
                {
                    transfer(&mut self.slots[i], &mut self.cursor, i32::MAX);
                }
            }
        }
    }

    fn quick_craft(&mut self, click: Click, creative: bool) {
        let Some(cursor) = self.cursor.clone() else {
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
                if self.storage().contains(&i)
                    && !drag.slots.contains(&i)
                    && (kind == 2 || drag.slots.len() < cursor.count() as usize)
                    && self.slots[i].as_ref().is_none_or(|s| {
                        s.same_item_and_components(&cursor) && s.count() < s.max_stack_size()
                    })
                {
                    drag.slots.push(i);
                }
                self.drag = Some(drag);
            }
            (2, Some(drag))
                if click.slot == -999 && kind == drag.kind && !drag.slots.is_empty() =>
            {
                let amount = if kind == 0 {
                    cursor.count() / drag.slots.len() as i32
                } else {
                    1
                };
                for i in drag.slots {
                    if kind == 2 {
                        self.slots[i] = Some(cursor.with_count(cursor.max_stack_size()));
                    } else {
                        transfer(&mut self.cursor, &mut self.slots[i], amount);
                    }
                }
            }
            _ => {}
        }
    }

    fn click(&mut self, click: Click, mode: GameMode, can_drop: bool) -> Slot {
        if click.kind != ClickKind::QuickCraft {
            self.drag = None;
        }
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
                    if button == 0 { i32::MAX } else { 1 },
                );
            }
            _ if !self.storage().contains(&i) => return None,
            ClickKind::Pickup if button <= 1 => self.pickup(i, button == 1),
            ClickKind::QuickMove if button <= 1 => self.quick_move(i),
            ClickKind::Swap if button <= 8 || button == 40 => {
                let offset = self.chest.saturating_sub(MAIN.start);
                self.slots.swap(i, menu_slot(button).unwrap() + offset);
            }
            ClickKind::Clone if creative && button == 2 && self.cursor.is_none() => {
                self.cursor = self.slots[i]
                    .as_ref()
                    .map(|s| s.with_count(s.max_stack_size()));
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
                    if button == 0 { 1 } else { i32::MAX },
                );
            }
            _ => {}
        }
        dropped
    }
}

#[cfg(test)]
#[path = "inventory_chest_tests.rs"]
mod chest_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::read_frame;
    use crate::protocol::ProtocolVersion;
    use crate::protocol_26_3::gameplay_tests::sample;
    use std::io::Cursor;

    fn diamond(count: u8) -> Slot {
        crate::blocks::stack::plain(bcore_registry::item::DIAMOND_BLOCK, count)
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
        assert_eq!(
            (inv.get(0).cloned(), inv.cursor.clone()),
            (diamond(3), diamond(4))
        );
        click(&mut inv, 9, 1, ClickKind::Pickup);
        assert_eq!(
            (inv.get(9).cloned(), inv.cursor.clone()),
            (diamond(1), diamond(3))
        );
        click(&mut inv, 9, 0, ClickKind::Pickup);
        click(&mut inv, 9, 0, ClickKind::QuickMove);
        assert_eq!(
            (inv.get(0).cloned(), inv.cursor.clone(), inv.get(9).cloned()),
            (diamond(7), None, None)
        );
        click(&mut inv, 36, 40, ClickKind::Swap);
        assert_eq!((inv.get(0), inv.get(40)), (None, diamond(7).as_ref()));
        inv.swap_hands();
        click(&mut inv, 36, 0, ClickKind::Pickup);
        inv.close();
        assert_eq!(
            (inv.get(0), inv.cursor.as_ref()),
            (diamond(7).as_ref(), None)
        );
        inv.set(9, diamond(63));
        click(&mut inv, 36, 0, ClickKind::Pickup);
        click(&mut inv, 9, 0, ClickKind::Pickup);
        assert_eq!((inv.get(9).cloned(), inv.cursor), (diamond(64), diamond(6)));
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
        assert_eq!((inv.cursor.clone(), inv.state), (diamond(7), 2));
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
            (
                inv.get(9).cloned(),
                inv.get(10).cloned(),
                inv.get(0).cloned(),
                inv.cursor.clone()
            ),
            (diamond(3), diamond(3), diamond(3), diamond(2))
        );
        inv.set(1, diamond(64));
        click(&mut inv, 11, 0, ClickKind::PickupAll);
        assert_eq!(
            (
                inv.get(9).cloned(),
                inv.get(10).cloned(),
                inv.get(0).cloned(),
                inv.get(1).cloned(),
                inv.cursor
            ),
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
        assert_eq!(inv.get(32), diamond(64).as_ref());
        assert_eq!(inv.insert(diamond(7).unwrap()), 0);
        inv.cursor = diamond(5);
        inv.close();
        assert_eq!(inv.cursor, diamond(5));
        assert_eq!(inv.get(40), None);
    }
}
