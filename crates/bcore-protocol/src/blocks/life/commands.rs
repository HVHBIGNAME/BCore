use super::{BlockOwner, Damage, PlayerContext, PlayerHandle, ServerState};
use crate::blocks::{bindings, packets::SimpleStack};
use crate::command::{PlayerCommand, XpChange, XpUnit};
use crate::gameplay::GameMode;
use crate::shared::PlayerId;

type Reply = Result<String, &'static str>;

impl BlockOwner {
    pub(in crate::blocks) fn change_mode(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        context: &mut PlayerContext,
        mode: GameMode,
    ) {
        if context.game_mode != mode {
            context.interaction_epoch = context.interaction_epoch.wrapping_add(1);
            context.motion = Default::default();
            context.game_mode = mode;
            self.cancel_mining(server, player.id);
        }
        let frames = crate::gameplay::encode_gamemode_switch(&player.uuid, mode);
        player.outbox.push(&frames.concat());
        server.broadcast_except(player.id, &frames[1]);
    }

    fn inspect(&self, player: &PlayerHandle, ctx: &PlayerContext, key: Option<&str>) -> Reply {
        use serde_json::json;
        let v = &ctx.life.vitals;
        let inv = self.inventories.get(&player.id);
        let slots: Vec<_> = (0..36)
            .chain([40])
            .filter_map(|index| {
                let stack = inv?.get(index)?;
                let item = bcore_registry::registry_key("ITEM", stack.item).expect("admitted item");
                let slot = if index == 40 { -106 } else { i32::from(index) };
                Some(json!({"Slot": slot, "id": item, "count": stack.count}))
            })
            .collect();
        let data = json!({
            "Pos": ctx.position, "Rotation": ctx.rotation, "OnGround": ctx.grounded,
            "Air": ctx.life.environment.air, "Fire": ctx.life.environment.fire,
            "TicksFrozen": ctx.life.environment.frozen,
            "Health": v.health, "foodLevel": v.food, "foodSaturationLevel": v.saturation,
            "foodExhaustionLevel": v.exhaustion, "XpLevel": ctx.life.xp.level,
            "XpP": ctx.life.xp.progress, "XpTotal": ctx.life.xp.total,
            "playerGameType": ctx.game_mode.id(), "SelectedItemSlot": inv.map_or(0, |i| i.selected),
            "Inventory": slots,
        });
        let value = match key {
            Some(field) => data.get(field).ok_or("Нет такого поля игрока")?,
            None => &data,
        };
        Ok(format!("{}: {value}", player.name))
    }

    pub(in crate::blocks) fn command_reply(
        server: &ServerState,
        source: Option<PlayerId>,
        result: Reply,
    ) {
        let (text, color) = match result {
            Ok(message) => (message, "yellow"),
            Err(error) => (error.to_owned(), "red"),
        };
        if let Some(id) = source {
            server.send_to(
                id,
                &crate::chat::encode_system_chat(
                    &crate::nbt::Component::colored(text, color),
                    false,
                ),
            );
        } else {
            println!("[BCore] {text}");
        }
    }

    pub(in crate::blocks) fn player_command(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        context: &mut PlayerContext,
        source: Option<PlayerId>,
        command: PlayerCommand,
    ) -> Reply {
        if let Some(id) = source {
            let op = server.player(id).ok_or("Отправитель вышел с сервера")?;
            let own_spawn = command == PlayerCommand::Spawn && id == player.id;
            if op.is_kicked() || (!own_spawn && !server.is_op(&op.name)) {
                return Err("Требуются права оператора");
            }
        }
        let name = &player.name;
        match command {
            PlayerCommand::Inspect(key) => self.inspect(player, context, key),
            PlayerCommand::Difficulty(setting) => {
                if let Some(mode) = setting {
                    server.set_difficulty(mode);
                }
                Ok(format!("Сложность: {:?}", server.difficulty()))
            }
            _ if !context.life.alive() => Err("Игрок мёртв"),
            PlayerCommand::Spawn | PlayerCommand::Teleport(_) => {
                let to = if let PlayerCommand::Teleport(to) = command {
                    to
                } else {
                    context.spawn
                };
                self.cancel_mining(server, player.id);
                player.outbox.push(&context.teleport(to));
                let [x, y, z] = to;
                Ok(format!("{name}: телепортация в {x}, {y}, {z}"))
            }
            PlayerCommand::Mode(mode) => {
                self.change_mode(server, player, context, mode);
                Ok(format!("{name}: режим игры {}", mode.name()))
            }
            _ if !context.ready() => Err("Игрок ещё не готов"),
            PlayerCommand::Kill => {
                context
                    .life
                    .hurt(context.game_mode, Damage::Kill, f32::MAX, player);
                Ok(format!("Игрок {name} убит"))
            }
            PlayerCommand::Give { item, count } => {
                if !bindings::supported_item(item, 1) {
                    return Err("Этот предмет пока не поддерживается");
                }
                let inventory = self.inventories.entry(player.id).or_default();
                // Simulate the insertion first. The command is atomic even at
                // the item-entity cap or when the last slot only partly fits.
                let mut after = inventory.clone();
                let mut left = count;
                while left > 0 {
                    let size = left.min(64) as u8;
                    let taken = after.insert(SimpleStack { item, count: size });
                    if taken != size {
                        return Err("В инвентаре недостаточно места");
                    }
                    left -= u32::from(taken);
                }
                *inventory = after;
                player.outbox.push(&inventory.content());
                let key = bcore_registry::registry_key("ITEM", item).expect("admitted item");
                Ok(format!("{name}: выдано {count} × {key}"))
            }
            PlayerCommand::Clear { item, limit } => {
                let inventory = self.inventories.entry(player.id).or_default();
                let n = inventory.clear(item, limit);
                if n == 0 {
                    return Err("Предметы не найдены");
                }
                if limit == 0 {
                    return Ok(format!("{name}: найдено предметов: {n}"));
                }
                player.outbox.push(&inventory.content());
                Ok(format!("{name}: удалено предметов: {n}"))
            }
            PlayerCommand::Experience { change, unit } => {
                let xp = &mut context.life.xp;
                let valid = match (unit, change) {
                    (XpUnit::Levels, XpChange::Set(level)) => {
                        xp.level = level;
                        true
                    }
                    (XpUnit::Levels, XpChange::Add(n)) => xp.add_levels(n),
                    (XpUnit::Points, XpChange::Set(n)) => xp.set_points(n),
                    (XpUnit::Points, XpChange::Add(n)) => xp.add_points(n),
                    (_, XpChange::Query) => true,
                };
                if !valid {
                    return Err("Значение опыта за пределами допустимого диапазона");
                }
                if change != XpChange::Query {
                    player.outbox.push(&xp.packet());
                }
                Ok(match unit {
                    XpUnit::Levels => format!("{name}: уровень {}", xp.level),
                    XpUnit::Points => {
                        format!("{name}: очки опыта {} / {}", xp.points(), xp.needed())
                    }
                })
            }
            PlayerCommand::GiveEffect {
                status,
                ticks,
                amplifier,
                visible,
            } => {
                if !context
                    .life
                    .effects
                    .give(player, status, ticks, amplifier, visible)
                {
                    return Err("Эффект уже действует");
                }
                let key = bcore_registry::registry_key("MOB_EFFECT", status as u32)
                    .expect("admitted effect");
                Ok(format!("{name}: применён эффект {key}"))
            }
            PlayerCommand::ClearEffect(status) => {
                let count = context.life.effects.clear(player, status);
                if count == 0 {
                    return Err("Нет подходящих эффектов");
                }
                Ok(format!("{name}: снято эффектов: {count}"))
            }
        }
    }
}
