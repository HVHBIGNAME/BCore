use crate::gameplay::encode_game_state_change;
use bcore_worldgen::loot::{LegacyRandom, LootRng};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Clear,
    Rain,
    Thunder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeatherCommand {
    kind: Kind,
    duration: Option<i32>,
}

impl WeatherCommand {
    pub(crate) fn parse(args: &str) -> Result<Self, &'static str> {
        let mut words = args.split(' ');
        let kind = match words.next() {
            Some("clear") => Kind::Clear,
            Some("rain") => Kind::Rain,
            Some("thunder") => Kind::Thunder,
            _ => return Err("command.unknown.argument"),
        };
        let duration = words.next().map(parse_duration).transpose()?;
        if words.next().is_some() {
            return Err("command.unknown.argument");
        }
        Ok(Self { kind, duration })
    }

    pub(crate) fn key(self) -> &'static str {
        match self.kind {
            Kind::Clear => "commands.weather.set.clear",
            Kind::Rain => "commands.weather.set.rain",
            Kind::Thunder => "commands.weather.set.thunder",
        }
    }

    pub(super) fn console(self) -> &'static str {
        match self.kind {
            Kind::Clear => "Установлена ясная погода",
            Kind::Rain => "Установлена дождливая погода",
            Kind::Thunder => "Установлена гроза",
        }
    }
}

fn parse_duration(raw: &str) -> Result<i32, &'static str> {
    // Brigadier reads only these characters before handing the suffix to TimeArgument.
    let len = raw
        .bytes()
        .take_while(|b| matches!(b, b'0'..=b'9' | b'.' | b'-'))
        .count();
    if len == 0 {
        return Err("parsing.float.expected");
    }
    let (number, unit) = raw.split_at(len);
    let amount = number.parse::<f32>().map_err(|_| "parsing.float.invalid")?;
    let scale = match unit {
        "" | "t" => 1.0,
        "s" => 20.0,
        "d" => 24_000.0,
        _ => return Err("argument.time.invalid_unit"),
    };
    let ticks = (amount * scale).round() as i32;
    if ticks < 1 {
        return Err("argument.time.tick_count_too_low");
    }
    Ok(ticks)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Weather {
    pub(crate) clear: i32,
    pub(crate) rain: i32,
    pub(crate) thunder: i32,
    pub(crate) raining: bool,
    pub(crate) thundering: bool,
    pub(crate) rain_level: f32,
    pub(crate) thunder_level: f32,
    pub(crate) rng: Option<u64>,
}

impl Weather {
    fn sample(&mut self, kind: Kind, seed: i64) -> i32 {
        let (min, max) = match kind {
            Kind::Clear => (12_000, 180_000),
            Kind::Rain => (12_000, 24_000),
            Kind::Thunder => (3_600, 15_600),
        };
        let mut rng = self
            .rng
            .and_then(LegacyRandom::from_state)
            .unwrap_or_else(|| LegacyRandom::new(seed));
        let ticks = min + rng.next_int(max - min + 1);
        self.rng = Some(rng.state());
        ticks
    }

    pub(crate) fn apply(&mut self, command: WeatherCommand, seed: i64) {
        let duration = command
            .duration
            .unwrap_or_else(|| self.sample(command.kind, seed));
        self.raining = command.kind != Kind::Clear;
        self.thundering = command.kind == Kind::Thunder;
        self.clear = if self.raining { 0 } else { duration };
        self.rain = if self.raining { duration } else { 0 };
        self.thunder = self.rain;
    }

    fn advance_timers(&mut self, seed: i64) {
        if self.clear > 0 {
            self.clear -= 1;
            self.thunder = i32::from(!self.thundering);
            self.rain = i32::from(!self.raining);
            self.thundering = false;
            self.raining = false;
            return;
        }
        // Expiration flips the flag. The following tick draws the next interval,
        // always thunder first when both timers need a draw.
        if self.thunder > 0 {
            self.thunder -= 1;
            if self.thunder == 0 {
                self.thundering = !self.thundering;
            }
        } else {
            self.thunder = self.sample(
                if self.thundering {
                    Kind::Thunder
                } else {
                    Kind::Clear
                },
                seed,
            );
        }
        if self.rain > 0 {
            self.rain -= 1;
            if self.rain == 0 {
                self.raining = !self.raining;
            }
        } else {
            self.rain = self.sample(
                if self.raining {
                    Kind::Rain
                } else {
                    Kind::Clear
                },
                seed,
            );
        }
    }

    pub(crate) fn tick(&mut self, advance: bool, seed: i64) -> Vec<u8> {
        if advance {
            self.advance_timers(seed);
        }
        let was_raining = self.rain_level > 0.2;
        let mut out = Vec::new();
        for (reason, level, active) in [
            (7, &mut self.rain_level, self.raining),
            (8, &mut self.thunder_level, self.thundering),
        ] {
            let next = (*level + if active { 0.01 } else { -0.01 }).clamp(0.0, 1.0);
            if next != *level {
                *level = next;
                out.extend(encode_game_state_change(reason, next));
            }
        }
        let raining = self.rain_level > 0.2;
        if raining != was_raining {
            out.extend(encode_game_state_change(if raining { 1 } else { 2 }, 0.0));
            out.extend(encode_game_state_change(7, self.rain_level));
            out.extend(encode_game_state_change(8, self.thunder_level));
        }
        out
    }

    pub(crate) fn login(&self) -> Vec<u8> {
        if self.rain_level <= 0.2 {
            return Vec::new();
        }
        let mut out = encode_game_state_change(1, 0.0);
        out.extend(encode_game_state_change(7, self.rain_level));
        // Login uses Level.getThunderLevel(1), while cycle events carry the raw gradient.
        out.extend(encode_game_state_change(
            8,
            self.thunder_level * self.rain_level,
        ));
        out
    }
}
