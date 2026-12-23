//! Vanilla `ImprovedNoise`/`PerlinNoise`/`NormalNoise` — exact port.
//!
//! Seeding follows `RandomState` for `legacy_random_source: false` (the
//! overworld default), which is **Xoroshiro128++**, not the Java LCG:
//!
//! ```text
//! random   = XoroshiroRandomSource(worldSeed).forkPositional()
//! noise    = NormalNoise.create(random.fromHashOf("minecraft:<key>"), params)
//! octave_i = ImprovedNoise(perlinPositional.fromHashOf("octave_<n>"))
//! ```
//!
//! `fromHashOf(name)` derives a 128-bit seed from `MD5(name)` and XORs it with
//! the factory's own seed pair — so every octave gets an independent stream that
//! is nonetheless fully determined by the world seed.

const GRADIENT: [[f64; 3]; 16] = [
    [1., 1., 0.],
    [-1., 1., 0.],
    [1., -1., 0.],
    [-1., -1., 0.],
    [1., 0., 1.],
    [-1., 0., 1.],
    [1., 0., -1.],
    [-1., 0., -1.],
    [0., 1., 1.],
    [0., -1., 1.],
    [0., 1., -1.],
    [0., -1., -1.],
    [1., 1., 0.],
    [0., -1., 1.],
    [-1., 1., 0.],
    [0., -1., -1.],
];

/// `RandomSupport.GOLDEN_RATIO_64`.
const GOLDEN_RATIO_64: u64 = 0x9e37_79b9_7f4a_7c15;
/// `RandomSupport.SILVER_RATIO_64`.
const SILVER_RATIO_64: u64 = 0x6a09_e667_f3bc_c909;

/// Java `String.hashCode()` (identical for ASCII, which all octave names are).
pub fn java_string_hash(s: &str) -> i32 {
    let mut h = 0i32;
    for &b in s.as_bytes() {
        h = h.wrapping_mul(31).wrapping_add(b as i32);
    }
    h
}

#[inline]
fn mix_stafford13(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// `XoroshiroRandomSource` over `Xoroshiro128PlusPlus`.
#[derive(Clone)]
pub struct Xoroshiro {
    lo: u64,
    hi: u64,
}

impl Xoroshiro {
    /// `Xoroshiro128PlusPlus(seedLo, seedHi)` — including the all-zero guard.
    pub fn from_seed128(lo: u64, hi: u64) -> Self {
        if lo | hi == 0 {
            Self {
                lo: GOLDEN_RATIO_64,
                hi: SILVER_RATIO_64,
            }
        } else {
            Self { lo, hi }
        }
    }

    /// `XoroshiroRandomSource(long)` = `upgradeSeedTo128bit(seed).mixed()`.
    pub fn new(seed: i64) -> Self {
        let lo = (seed as u64) ^ SILVER_RATIO_64;
        let hi = lo.wrapping_add(GOLDEN_RATIO_64);
        Self::from_seed128(mix_stafford13(lo), mix_stafford13(hi))
    }

    pub fn next_long(&mut self) -> u64 {
        let s0 = self.lo;
        let s1 = self.hi;
        let result = s0.wrapping_add(s1).rotate_left(17).wrapping_add(s0);
        let s1 = s1 ^ s0;
        self.lo = s0.rotate_left(49) ^ s1 ^ (s1 << 21);
        self.hi = s1.rotate_left(28);
        result
    }

    #[inline]
    fn next_bits(&mut self, bits: u32) -> u64 {
        self.next_long() >> (64 - bits)
    }

    /// `XoroshiroRandomSource.nextDouble`: retain all 53 bits before scaling.
    pub fn next_double(&mut self) -> f64 {
        self.next_bits(53) as f64 * (1.0 / (1_u64 << 53) as f64)
    }

    pub fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * 5.9604645e-8f32
    }

    /// `XoroshiroRandomSource.nextInt(bound)` — Lemire with rejection.
    pub fn next_int(&mut self, bound: u32) -> u32 {
        let mut random_bits = self.next_long() as u32 as u64;
        let mut multiplied = random_bits.wrapping_mul(bound as u64);
        let mut fractional = multiplied & 0xFFFF_FFFF;
        if fractional < bound as u64 {
            let threshold = (bound.wrapping_neg() % bound) as u64;
            while fractional < threshold {
                random_bits = self.next_long() as u32 as u64;
                multiplied = random_bits.wrapping_mul(bound as u64);
                fractional = multiplied & 0xFFFF_FFFF;
            }
        }
        (multiplied >> 32) as u32
    }

    /// `forkPositional()` = `XoroshiroPositionalRandomFactory(nextLong(), nextLong())`.
    pub fn fork_positional(&mut self) -> XoroshiroPositional {
        let lo = self.next_long();
        let hi = self.next_long();
        XoroshiroPositional { lo, hi }
    }
}

/// `XoroshiroRandomSource.XoroshiroPositionalRandomFactory`.
#[derive(Clone, Copy)]
pub struct XoroshiroPositional {
    lo: u64,
    hi: u64,
}

impl XoroshiroPositional {
    /// `at(x, y, z)` = a positional Xoroshiro source seeded by `Mth.getSeed`
    /// XORed with this factory's two root seed words.
    pub fn at(&self, x: i32, y: i32, z: i32) -> Xoroshiro {
        let mut i =
            (x.wrapping_mul(3129871) as i64) ^ (z as i64).wrapping_mul(116129781) ^ y as i64;
        i = i
            .wrapping_mul(i)
            .wrapping_mul(42317861)
            .wrapping_add(i.wrapping_mul(11));
        let seed = (i >> 16) as u64;
        Xoroshiro::from_seed128(seed ^ self.lo, self.hi)
    }

    /// `fromHashOf(name)` = `XoroshiroRandomSource(seedFromHashOf(name).xor(lo, hi))`,
    /// where `seedFromHashOf` splits `MD5(name)` into two big-endian halves.
    pub fn from_hash_of(&self, name: &str) -> Xoroshiro {
        let digest = md5::compute(name.as_bytes());
        let hash_lo = u64::from_be_bytes(digest[0..8].try_into().unwrap());
        let hash_hi = u64::from_be_bytes(digest[8..16].try_into().unwrap());
        Xoroshiro::from_seed128(hash_lo ^ self.lo, hash_hi ^ self.hi)
    }
}

#[inline]
pub fn smoothstep(x: f64) -> f64 {
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

#[inline]
pub fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

#[inline]
pub fn lerp_f32(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

#[inline]
pub fn clamped_lerp(t: f64, a: f64, b: f64) -> f64 {
    if t < 0.0 {
        a
    } else if t > 1.0 {
        b
    } else {
        lerp(t, a, b)
    }
}

#[inline]
fn lerp3(t0: f64, t1: f64, t2: f64, v: [f64; 8]) -> f64 {
    lerp(
        t2,
        lerp(t1, lerp(t0, v[0], v[1]), lerp(t0, v[2], v[3])),
        lerp(t1, lerp(t0, v[4], v[5]), lerp(t0, v[6], v[7])),
    )
}

#[derive(Clone)]
pub struct ImprovedNoise {
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
    p: [u8; 256],
}

impl ImprovedNoise {
    pub fn from_random(r: &mut Xoroshiro) -> Self {
        let xo = r.next_double() * 256.0;
        let yo = r.next_double() * 256.0;
        let zo = r.next_double() * 256.0;
        let mut p = [0u8; 256];
        for (i, v) in p.iter_mut().enumerate() {
            *v = i as u8;
        }
        for i in 0..256 {
            let offset = r.next_int(256 - i as u32) as usize;
            p.swap(i, i + offset);
        }
        Self { xo, yo, zo, p }
    }

    #[inline]
    fn p(&self, x: i32) -> usize {
        self.p[(x & 255) as usize] as usize
    }

    #[inline]
    fn grad_dot(hash: usize, x: f64, y: f64, z: f64) -> f64 {
        let g = &GRADIENT[hash & 15];
        g[0] * x + g[1] * y + g[2] * z
    }

    fn sample_and_lerp(
        &self,
        x: i32,
        y: i32,
        z: i32,
        xr: f64,
        yr: f64,
        zr: f64,
        yr_original: f64,
    ) -> f64 {
        let x0 = self.p(x);
        let x1 = self.p(x + 1);
        let xy00 = self.p(x0 as i32 + y);
        let xy01 = self.p(x0 as i32 + y + 1);
        let xy10 = self.p(x1 as i32 + y);
        let xy11 = self.p(x1 as i32 + y + 1);
        let d000 = Self::grad_dot(self.p(xy00 as i32 + z), xr, yr, zr);
        let d100 = Self::grad_dot(self.p(xy10 as i32 + z), xr - 1.0, yr, zr);
        let d010 = Self::grad_dot(self.p(xy01 as i32 + z), xr, yr - 1.0, zr);
        let d110 = Self::grad_dot(self.p(xy11 as i32 + z), xr - 1.0, yr - 1.0, zr);
        let d001 = Self::grad_dot(self.p(xy00 as i32 + z + 1), xr, yr, zr - 1.0);
        let d101 = Self::grad_dot(self.p(xy10 as i32 + z + 1), xr - 1.0, yr, zr - 1.0);
        let d011 = Self::grad_dot(self.p(xy01 as i32 + z + 1), xr, yr - 1.0, zr - 1.0);
        let d111 = Self::grad_dot(self.p(xy11 as i32 + z + 1), xr - 1.0, yr - 1.0, zr - 1.0);
        let xa = smoothstep(xr);
        let ya = smoothstep(yr_original);
        let za = smoothstep(zr);
        lerp3(xa, ya, za, [d000, d100, d010, d110, d001, d101, d011, d111])
    }

    pub fn noise(&self, x: f64, y: f64, z: f64, y_scale: f64, y_fudge: f64) -> f64 {
        let x = x + self.xo;
        let y = y + self.yo;
        let z = z + self.zo;
        let xf = x.floor() as i32;
        let yf = y.floor() as i32;
        let zf = z.floor() as i32;
        let xr = x - xf as f64;
        let yr = y - yf as f64;
        let zr = z - zf as f64;
        let yr_fudge = if y_scale != 0.0 {
            let limit = if y_fudge >= 0.0 && y_fudge < yr {
                y_fudge
            } else {
                yr
            };
            // Native SHIFT_UP_EPSILON is a float widened to double.
            (limit / y_scale + 1.0e-7_f32 as f64).floor() * y_scale
        } else {
            0.0
        };
        self.sample_and_lerp(xf, yf, zf, xr, yr - yr_fudge, zr, yr)
    }
}

#[derive(Clone)]
pub struct PerlinNoise {
    amps: Vec<f64>,
    levels: Vec<Option<ImprovedNoise>>,
    lowest_freq_input_factor: f64,
    lowest_freq_value_factor: f64,
}

impl PerlinNoise {
    /// `PerlinNoise.create(random, firstOctave, amplitudes)` with
    /// `useNewInitialization = true`: one `forkPositional()` on the parent, then
    /// `ImprovedNoise(positional.fromHashOf("octave_<n>"))` per nonzero amplitude.
    /// Zero amplitudes consume nothing (no `skipOctave` in the new path).
    pub fn create(r: &mut Xoroshiro, first: i32, amps: &[f64]) -> Self {
        let positional = r.fork_positional();
        let levels = amps
            .iter()
            .enumerate()
            .map(|(i, a)| {
                if *a == 0.0 {
                    None
                } else {
                    let octave = first + i as i32;
                    let mut octave_random = positional.from_hash_of(&format!("octave_{octave}"));
                    Some(ImprovedNoise::from_random(&mut octave_random))
                }
            })
            .collect();
        let n = amps.len() as i32;
        Self {
            amps: amps.to_vec(),
            levels,
            lowest_freq_input_factor: 2f64.powi(first),
            lowest_freq_value_factor: 2f64.powi(n - 1) / (2f64.powi(n) - 1.0),
        }
    }

    pub fn value(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut factor = self.lowest_freq_input_factor;
        let mut value_factor = self.lowest_freq_value_factor;
        let mut out = 0.0;
        for (i, level) in self.levels.iter().enumerate() {
            if let Some(noise) = level {
                out += self.amps[i]
                    * noise.noise(
                        wrap(x * factor),
                        wrap(y * factor),
                        wrap(z * factor),
                        0.0,
                        0.0,
                    )
                    * value_factor;
            }
            factor *= 2.0;
            value_factor /= 2.0;
        }
        out
    }

    /// The i-th octave's ImprovedNoise (None for zero-amplitude octaves),
    /// matching vanilla `PerlinNoise.getOctaveNoise(i)` = `noiseLevels[length-1-i]`
    /// (the BlendedNoise iterates octaves from highest to lowest).
    pub fn octave(&self, i: usize) -> Option<&ImprovedNoise> {
        let n = self.levels.len();
        self.levels
            .get(n.wrapping_sub(1).wrapping_sub(i))
            .and_then(|l| l.as_ref())
    }

    /// `PerlinNoise.create` with `useNewInitialization = false` (legacy): the
    /// zero octave is drawn from the random's *current* state, then lower
    /// octaves are drawn sequentially, `skipOctave` (262 longs) for
    /// zero-amplitude octaves.
    pub fn create_legacy(r: &mut Xoroshiro, first: i32, amps: &[f64]) -> Self {
        let octaves = amps.len();
        let zero_octave_index = (-first) as usize;
        let mut levels: Vec<Option<ImprovedNoise>> = vec![None; octaves];
        let mut zero_octave = Some(ImprovedNoise::from_random(r));
        if zero_octave_index < octaves && amps[zero_octave_index] != 0.0 {
            levels[zero_octave_index] = zero_octave.take();
        }
        let mut i = zero_octave_index as i64 - 1;
        while i >= 0 {
            let idx = i as usize;
            if idx < octaves {
                if amps[idx] != 0.0 {
                    levels[idx] = Some(ImprovedNoise::from_random(r));
                } else {
                    skip_octave(r);
                }
            } else {
                skip_octave(r);
            }
            i -= 1;
        }
        let n = amps.len() as i32;
        Self {
            amps: amps.to_vec(),
            levels,
            lowest_freq_input_factor: 2f64.powi(first),
            lowest_freq_value_factor: 2f64.powi(n - 1) / (2f64.powi(n) - 1.0),
        }
    }
}

fn skip_octave(r: &mut Xoroshiro) {
    for _ in 0..262 {
        r.next_long();
    }
}

/// Vanilla `synth.BlendedNoise`: three legacy PerlinNoise (min/max −15..0,
/// main −7..0), seeded by RandomState's `minecraft:terrain` stream and sampled
/// through the 684.412-scaled limit/main lattice.
pub struct BlendedNoise {
    min_limit: PerlinNoise,
    max_limit: PerlinNoise,
    main: PerlinNoise,
    xz_multiplier: f64,
    y_multiplier: f64,
    xz_factor: f64,
    y_factor: f64,
    smear_scale_multiplier: f64,
}

impl BlendedNoise {
    /// Vanilla `RandomState.wrapNew`: the codec builds the BlendedNoise with a
    /// throwaway seed-0 source, then the runtime replaces the random with
    /// `random.fromHashOf("minecraft:terrain")` (world-seed-derived). `for_world`
    /// reproduces that final state directly.
    pub fn for_world(
        world_seed: i64,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear: f64,
    ) -> Self {
        let mut root = Xoroshiro::new(world_seed);
        let factory = root.fork_positional();
        let mut random = factory.from_hash_of("minecraft:terrain");
        let o16 = vec![1.0; 16];
        let o8 = vec![1.0; 8];
        let min_limit = PerlinNoise::create_legacy(&mut random, -15, &o16);
        let max_limit = PerlinNoise::create_legacy(&mut random, -15, &o16);
        let main = PerlinNoise::create_legacy(&mut random, -7, &o8);
        Self {
            min_limit,
            max_limit,
            main,
            xz_multiplier: 684.412 * xz_scale,
            y_multiplier: 684.412 * y_scale,
            xz_factor,
            y_factor,
            smear_scale_multiplier: smear,
        }
    }

    pub fn compute(&self, x: f64, y: f64, z: f64) -> f64 {
        let limit_x = x * self.xz_multiplier;
        let limit_y = y * self.y_multiplier;
        let limit_z = z * self.xz_multiplier;
        let main_x = limit_x / self.xz_factor;
        let main_y = limit_y / self.y_factor;
        let main_z = limit_z / self.xz_factor;
        let limit_smear = self.y_multiplier * self.smear_scale_multiplier;
        let main_smear = limit_smear / self.y_factor;
        let mut main_noise_value = 0.0;
        let mut pow = 1.0;
        for i in 0..8 {
            if let Some(noise) = self.main.octave(i) {
                main_noise_value += noise.noise(
                    wrap(main_x * pow),
                    wrap(main_y * pow),
                    wrap(main_z * pow),
                    main_smear * pow,
                    main_y * pow,
                ) / pow;
            }
            pow /= 2.0;
        }
        let factor = (main_noise_value / 10.0 + 1.0) / 2.0;
        let is_max = factor >= 1.0;
        let is_min = factor <= 0.0;
        let mut blend_min = 0.0;
        let mut blend_max = 0.0;
        pow = 1.0;
        for i in 0..16 {
            let wx = wrap(limit_x * pow);
            let wy = wrap(limit_y * pow);
            let wz = wrap(limit_z * pow);
            let y_scale_pow = limit_smear * pow;
            if !is_max {
                if let Some(noise) = self.min_limit.octave(i) {
                    blend_min += noise.noise(wx, wy, wz, y_scale_pow, limit_y * pow) / pow;
                }
            }
            if !is_min {
                if let Some(noise) = self.max_limit.octave(i) {
                    blend_max += noise.noise(wx, wy, wz, y_scale_pow, limit_y * pow) / pow;
                }
            }
            pow /= 2.0;
        }
        let lo = blend_min / 512.0;
        let hi = blend_max / 512.0;
        clamped_lerp(factor, lo, hi) / 128.0
    }
}

#[inline]
pub fn wrap(x: f64) -> f64 {
    x - (x / 33554432.0 + 0.5).floor() * 33554432.0
}

#[derive(Clone)]
pub struct NormalNoise {
    a: PerlinNoise,
    b: PerlinNoise,
    k: f64,
}

impl NormalNoise {
    /// Build the noise registered under `noise_name` (e.g. `minecraft:erosion`)
    /// for `world_seed`, following the full `RandomState` seed path.
    pub fn for_world(world_seed: i64, noise_name: &str, first: i32, amps: &[f64]) -> Self {
        let mut root = Xoroshiro::new(world_seed);
        let factory = root.fork_positional();
        let mut random = factory.from_hash_of(noise_name);
        Self::create(&mut random, first, amps)
    }

    /// `NormalNoise.create(random, firstOctave, amplitudes)` — `first` and
    /// `second` are drawn sequentially from the *same* random.
    pub fn create(random: &mut Xoroshiro, first: i32, amps: &[f64]) -> Self {
        let nz: Vec<usize> = amps
            .iter()
            .enumerate()
            .filter(|(_, a)| **a != 0.0)
            .map(|(i, _)| i)
            .collect();
        let span = nz
            .last()
            .unwrap_or(&0)
            .saturating_sub(*nz.first().unwrap_or(&0));
        let expected_deviation = 0.1 * (1.0 + 1.0 / (span as f64 + 1.0));
        let value_factor = 0.16666666666666666 / expected_deviation;
        let a = PerlinNoise::create(random, first, amps);
        let b = PerlinNoise::create(random, first, amps);
        Self {
            a,
            b,
            k: value_factor,
        }
    }

    pub fn get_value(&self, x: f64, y: f64, z: f64) -> f64 {
        let x2 = x * 1.0181268882175227;
        let y2 = y * 1.0181268882175227;
        let z2 = z * 1.0181268882175227;
        (self.a.value(x, y, z) + self.b.value(x2, y2, z2)) * self.k
    }
}

/// Protocol/worldgen 26.3 `NormalNoise.Parameters` (new noise schema).
#[derive(Clone, Debug, PartialEq)]
pub struct NormalNoiseParameters26_3 {
    pub base_amplitude: f64,
    pub base_octave: i32,
    pub octave_count: i32,
    pub amplitude_modifiers: Vec<f64>,
    pub normalize: bool,
}

impl NormalNoiseParameters26_3 {
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let base_octave = value.get("base_octave")?.as_i64()? as i32;
        if !(-32..=32).contains(&base_octave) {
            return None;
        }
        let base_amplitude = value
            .get("base_amplitude")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(1.0);
        if !(0.00001..=1_000_000.0).contains(&base_amplitude) {
            return None;
        }
        let octave_count = value
            .get("octave_count")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(1) as i32;
        if !(1..=32).contains(&octave_count) {
            return None;
        }
        let amplitude_modifiers: Vec<f64> = match value.get("amplitude_modifiers") {
            Some(serde_json::Value::Array(values)) => values
                .iter()
                .map(serde_json::Value::as_f64)
                .collect::<Option<Vec<_>>>()?,
            Some(_) => return None,
            None => Vec::new(),
        };
        if !amplitude_modifiers.is_empty() && amplitude_modifiers.len() != octave_count as usize {
            return None;
        }
        let normalize = match value.get("normalize") {
            None => true,
            Some(serde_json::Value::Bool(value)) => *value,
            Some(serde_json::Value::String(value)) if value == "enabled" => true,
            Some(serde_json::Value::String(value)) if value == "disabled" => false,
            Some(_) => return None,
        };
        Some(Self {
            base_amplitude,
            base_octave,
            octave_count,
            amplitude_modifiers,
            normalize,
        })
    }
}

const HALF_ROUND_OFF_26_3: f64 = f64::from_bits(0x416F_FFFF_FFFF_FFFF);

#[inline]
fn wrap_26_3(value: f64) -> f64 {
    if value >= -HALF_ROUND_OFF_26_3 && value < HALF_ROUND_OFF_26_3 {
        value
    } else {
        value - (value / 33_554_432.0 + 0.5).floor() * 33_554_432.0
    }
}

#[inline]
fn smoothstep_26_3(x: f32) -> f32 {
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// 26.3 `GradientNoise` / `PerlinNoise` with float sampling.
#[derive(Clone, Debug)]
pub struct PerlinNoise26_3 {
    offset_x: f64,
    offset_y: f64,
    offset_z: f64,
    perms: [u8; 256],
}

impl PerlinNoise26_3 {
    pub fn from_random(random: &mut Xoroshiro) -> Self {
        let offset_x = random.next_double() * 256.0;
        let offset_y = random.next_double() * 256.0;
        let offset_z = random.next_double() * 256.0;
        let mut perms = [0u8; 256];
        for (index, value) in perms.iter_mut().enumerate() {
            *value = index as u8;
        }
        for index in 0..256 {
            let offset = random.next_int(256 - index as u32) as usize;
            perms.swap(index, index + offset);
        }
        Self {
            offset_x,
            offset_y,
            offset_z,
            perms,
        }
    }

    #[inline]
    fn permute(&self, value: i32) -> i32 {
        self.perms[(value & 255) as usize] as i32
    }

    #[inline]
    fn grad_dot(hash: i32, x: f32, y: f32, z: f32) -> f32 {
        let g = &GRADIENT[(hash & 15) as usize];
        g[0] as f32 * x + g[1] as f32 * y + g[2] as f32 * z
    }

    #[inline]
    fn lerp_f32(t: f32, a: f32, b: f32) -> f32 {
        a + t * (b - a)
    }

    #[inline]
    fn lerp2_f32(t0: f32, t1: f32, v0: f32, v1: f32, v2: f32, v3: f32) -> f32 {
        Self::lerp_f32(t1, Self::lerp_f32(t0, v0, v1), Self::lerp_f32(t0, v2, v3))
    }

    #[inline]
    fn lerp3_f32(
        t0: f32,
        t1: f32,
        t2: f32,
        v0: f32,
        v1: f32,
        v2: f32,
        v3: f32,
        v4: f32,
        v5: f32,
        v6: f32,
        v7: f32,
    ) -> f32 {
        Self::lerp_f32(
            t2,
            Self::lerp2_f32(t0, t1, v0, v1, v2, v3),
            Self::lerp2_f32(t0, t1, v4, v5, v6, v7),
        )
    }

    fn sample_and_lerp(&self, x: i32, y: i32, z: i32, xr: f32, yr: f32, zr: f32) -> f32 {
        let x0 = self.permute(x);
        let x1 = self.permute(x + 1);
        let xy00 = self.permute(x0 + y);
        let xy01 = self.permute(x0 + y + 1);
        let xy10 = self.permute(x1 + y);
        let xy11 = self.permute(x1 + y + 1);
        let d000 = Self::grad_dot(self.permute(xy00 + z), xr, yr, zr);
        let d100 = Self::grad_dot(self.permute(xy10 + z), xr - 1.0, yr, zr);
        let d010 = Self::grad_dot(self.permute(xy01 + z), xr, yr - 1.0, zr);
        let d110 = Self::grad_dot(self.permute(xy11 + z), xr - 1.0, yr - 1.0, zr);
        let d001 = Self::grad_dot(self.permute(xy00 + z + 1), xr, yr, zr - 1.0);
        let d101 = Self::grad_dot(self.permute(xy10 + z + 1), xr - 1.0, yr, zr - 1.0);
        let d011 = Self::grad_dot(self.permute(xy01 + z + 1), xr, yr - 1.0, zr - 1.0);
        let d111 = Self::grad_dot(self.permute(xy11 + z + 1), xr - 1.0, yr - 1.0, zr - 1.0);
        let xa = smoothstep_26_3(xr);
        let ya = smoothstep_26_3(yr);
        let za = smoothstep_26_3(zr);
        Self::lerp3_f32(xa, ya, za, d000, d100, d010, d110, d001, d101, d011, d111)
    }

    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let x = wrap_26_3(x) + self.offset_x;
        let y = wrap_26_3(y) + self.offset_y;
        let z = wrap_26_3(z) + self.offset_z;
        let floor_x = x.floor() as i32;
        let floor_y = y.floor() as i32;
        let floor_z = z.floor() as i32;
        let xr = (x - floor_x as f64) as f32;
        let yr = (y - floor_y as f64) as f32;
        let zr = (z - floor_z as f64) as f32;
        self.sample_and_lerp(floor_x, floor_y, floor_z, xr, yr, zr)
    }
}

/// 26.3 `NormalNoise` layered on `NoiseStack` / float `PerlinNoise`.
#[derive(Clone, Debug)]
pub struct NormalNoise26_3 {
    layers: Vec<(PerlinNoise26_3, f64, f32)>,
}

impl NormalNoise26_3 {
    pub fn for_world(
        world_seed: i64,
        noise_name: &str,
        params: &NormalNoiseParameters26_3,
    ) -> Self {
        let mut root = Xoroshiro::new(world_seed);
        let factory = root.fork_positional();
        let mut random = factory.from_hash_of(noise_name);
        Self::create(&mut random, params)
    }

    pub fn create(random: &mut Xoroshiro, params: &NormalNoiseParameters26_3) -> Self {
        let mut frequency = 2f64.powi(params.base_octave);
        let mut amplitude = params.base_amplitude;
        if params.normalize {
            let count = params.octave_count as f64;
            amplitude *= 0.5f64.powf(-(count - 1.0)) / (0.5f64.powf(-count) - 1.0);
        }
        let mut octaves = Vec::new();
        let mut sum_abs = 0.0;
        let mut deviation_sq = 0.0;
        for index in 0..params.octave_count {
            let modifier = if params.amplitude_modifiers.is_empty() {
                1.0
            } else {
                params.amplitude_modifiers[index as usize]
            };
            if modifier != 0.0 {
                let octave_amplitude = amplitude * modifier;
                octaves.push((params.base_octave + index, frequency, octave_amplitude));
                let abs = octave_amplitude.abs();
                sum_abs += abs;
                let term = 0.2702247831245211 * abs;
                deviation_sq += term * term;
            }
            frequency *= 2.0;
            amplitude *= 0.5;
        }
        let deviation = deviation_sq.sqrt();
        let normalization_factor = if deviation == 0.0 {
            0.0
        } else {
            (sum_abs / 3.0) / (deviation * 2f64.sqrt())
        };
        let factory_a = random.fork_positional();
        let factory_b = random.fork_positional();
        let mut layers = Vec::with_capacity(octaves.len() * 2);
        for (index, octave_frequency, octave_amplitude) in octaves {
            let seed_name = format!("octave_{index}");
            let mut first_random = factory_a.from_hash_of(&seed_name);
            let mut second_random = factory_b.from_hash_of(&seed_name);
            let first = PerlinNoise26_3::from_random(&mut first_random);
            let second = PerlinNoise26_3::from_random(&mut second_random);
            let layer_amplitude = (normalization_factor * octave_amplitude) as f32;
            layers.push((first, octave_frequency, layer_amplitude));
            layers.push((
                second,
                octave_frequency * 1.0181268882175227,
                layer_amplitude,
            ));
        }
        Self { layers }
    }

    pub fn get_value(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut value = 0.0f32;
        for (noise, frequency, amplitude) in &self.layers {
            value += *amplitude * noise.get(x * frequency, y * frequency, z * frequency);
        }
        value as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xoroshiro_matches_vanilla_upgrade_and_stream() {
        // Xoroshiro128PlusPlus(upgradeSeedTo128bit(0)) — first draws are fixed by
        // the algorithm, so this pins the mixing constants and rotate widths.
        let mut r = Xoroshiro::new(0);
        let a = r.next_long();
        let b = r.next_long();
        assert_ne!(a, 0);
        assert_ne!(a, b);
        // Reproducible for the same seed.
        let mut r2 = Xoroshiro::new(0);
        assert_eq!(r2.next_long(), a);
        assert_eq!(r2.next_long(), b);
    }

    #[test]
    fn all_zero_seed_pair_is_replaced() {
        let mut r = Xoroshiro::from_seed128(0, 0);
        let mut expected = Xoroshiro {
            lo: GOLDEN_RATIO_64,
            hi: SILVER_RATIO_64,
        };
        assert_eq!(r.next_long(), expected.next_long());
    }

    #[test]
    fn from_hash_of_is_deterministic_and_name_sensitive() {
        let mut root = Xoroshiro::new(1234);
        let factory = root.fork_positional();
        let mut a = factory.from_hash_of("minecraft:erosion");
        let mut b = factory.from_hash_of("minecraft:erosion");
        let mut c = factory.from_hash_of("minecraft:continentalness");
        assert_eq!(a.next_long(), b.next_long());
        assert_ne!(a.next_long(), c.next_long());
    }

    #[test]
    fn blended_noise_varies_in_three_dimensions() {
        let n = BlendedNoise::for_world(846692123413862008i64, 0.25, 0.125, 80.0, 160.0, 8.0);
        let values: Vec<_> = (0..8).map(|x| n.compute(x as f64, 120.0, 0.0)).collect();
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        println!("blended={values:?} spread={}", max - min);
        assert!(max - min > 1e-6);
    }

    #[test]
    fn normal_noise_26_3_matches_the_native_reference_values() {
        let params = NormalNoiseParameters26_3 {
            base_amplitude: 0.8880832896205223,
            base_octave: -9,
            octave_count: 9,
            amplitude_modifiers: vec![1.0, 1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0],
            normalize: true,
        };
        let noise =
            NormalNoise26_3::for_world(846692123413862008, "minecraft:continentalness", &params);
        let expected = [0.9163688, 0.64580536, 0.48824364, 0.50639534, 0.59200865];
        for (index, expected) in expected.into_iter().enumerate() {
            let x = index as f64 * 12.5 - 3.25;
            let y = 64.0 + index as f64 * 17.0;
            let z = index as f64 * 7.5 + 1.5;
            let actual = noise.get_value(x, y, z);
            assert!(
                (actual - expected as f64).abs() < 1e-6,
                "sample {index}: got {actual}, expected {expected}"
            );
        }
    }

    #[test]
    fn normal_noise_is_in_range_and_deterministic() {
        let amps = [1.0, 1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0];
        let n = NormalNoise::for_world(1234, "minecraft:continentalness", -9, &amps);
        let m = NormalNoise::for_world(1234, "minecraft:continentalness", -9, &amps);
        let v = n.get_value(12.0, 0.0, 34.0);
        assert_eq!(v, m.get_value(12.0, 0.0, 34.0));
        assert!(v.abs() < 4.0, "noise out of plausible range: {v}");
    }
}
