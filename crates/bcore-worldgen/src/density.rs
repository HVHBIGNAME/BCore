//! Vanilla-style density-function evaluation primitives.
//! The JSON reader intentionally has no dependency on serde, keeping worldgen usable standalone.
use crate::fast_hash::FastMap;
use crate::noise_perlin;
use crate::simplex::NoiseRegistry;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

mod chunk;
pub(crate) use chunk::ChunkDensity;

pub fn noise_registry() -> &'static NoiseRegistry {
    static REGISTRY: OnceLock<NoiseRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| build_noise_registry(crate::assets::bundled(), crate::assets::load))
}

/// Noise registry backed by the staged 26.3 worldgen bundle (new noise schema).
pub fn noise_registry_26_3() -> &'static NoiseRegistry {
    static REGISTRY: OnceLock<NoiseRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        build_noise_registry(crate::assets::bundled_26_3(), crate::assets::load_26_3)
    })
}

fn build_noise_registry(
    bundle: &std::collections::BTreeMap<String, serde_json::Value>,
    load: fn(&str) -> Result<serde_json::Value, String>,
) -> NoiseRegistry {
    let mut registry = NoiseRegistry::default();
    for path in bundle.keys().filter(|path| path.starts_with("noise/")) {
        let value = load(path).expect("vanilla noise definition");
        let name = path
            .strip_prefix("noise/")
            .unwrap()
            .strip_suffix(".json")
            .unwrap();
        registry.defs.insert(
            name.to_owned(),
            crate::simplex::NoiseDefinition::from_json(&value)
                .unwrap_or_else(|| panic!("invalid noise definition {path}")),
        );
    }
    registry
}

fn active_noise_registry(v26_3: bool) -> &'static NoiseRegistry {
    if v26_3 {
        noise_registry_26_3()
    } else {
        noise_registry()
    }
}

/// Evaluate a density function with the staged 26.3 assets/noise registry.
pub fn evaluate_26_3(f: &DensityFunction, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
    let ctx = EvalContext {
        v26_3: true,
        ..*ctx
    };
    f.evaluate(x, y, z, &ctx)
}

/// Resolve a router field through the same bundled/explicit datapack as worldgen.
pub fn parse_router(settings: &str, field: &str) -> Result<DensityFunction, String> {
    let settings = crate::assets::load(&format!("noise_settings/{settings}.json"))?;
    let function = settings["noise_router"]
        .get(field)
        .ok_or_else(|| format!("unknown noise router field {field}"))?;
    parse_json(&function.to_string())
}

#[derive(Debug, Clone, Copy)]
pub enum RarityMapper {
    Tunnels,
    Caves,
}

impl RarityMapper {
    #[inline]
    fn scale(self, rarity: f64) -> f64 {
        match self {
            Self::Tunnels if rarity < -0.5 => 0.75,
            Self::Tunnels if rarity < 0.0 => 1.0,
            Self::Tunnels if rarity < 0.5 => 1.5,
            Self::Tunnels => 2.0,
            Self::Caves if rarity < -0.75 => 0.5,
            Self::Caves if rarity < -0.5 => 0.75,
            Self::Caves if rarity < 0.5 => 1.0,
            Self::Caves if rarity < 0.75 => 2.0,
            Self::Caves => 3.0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum DensityFunction {
    /// A named definition shared within one parse. Clones retain its immutable
    /// identity; separately parsed roots own independent definitions.
    Reference(Arc<Self>),
    Constant(f64),
    Noise {
        name: String,
        xz: f64,
        y: f64,
    },
    Add(Box<Self>, Box<Self>),
    Mul(Box<Self>, Box<Self>),
    Min(Box<Self>, Box<Self>),
    Max(Box<Self>, Box<Self>),
    Clamp(Box<Self>, f64, f64),
    Abs(Box<Self>),
    Square(Box<Self>),
    Cube(Box<Self>),
    Lerp {
        alpha: Box<Self>,
        min: Box<Self>,
        max: Box<Self>,
    },
    Range {
        input: Box<Self>,
        min: f64,
        max: f64,
        when_in: Box<Self>,
        when_out: Box<Self>,
    },
    YGradient {
        from: i32,
        to: i32,
        from_value: f64,
        to_value: f64,
    },
    Spline {
        coordinate: Box<Self>,
        points: Vec<(f64, Box<Self>, f64)>,
    },
    Squeeze(Box<Self>),
    Interpolated(Box<Self>),
    InterpolatedSized {
        inner: Box<Self>,
        cell_width: i32,
        cell_height: i32,
    },
    BlendDensity(Box<Self>),
    ShiftA(String),
    ShiftB(String),
    Cache2d(Box<Self>),
    CacheAllInCell(Box<Self>),
    FlatCache(Box<Self>),
    CacheOnce(Box<Self>),
    BlendOffset(Box<Self>),
    BlendAlpha(Box<Self>),
    WeirdScaledSampler {
        input: Box<Self>,
        noise: String,
        /// Vanilla's `QuantizedSpaghettiRarity` mapper, not a fixed multiplier.
        rarity_mapper: RarityMapper,
    },
    EndIslands,
    OldBlendedNoise {
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear: f64,
    },
    NoOp(Box<Self>),
    QuarterNegative(Box<Self>),
    HalfNegative(Box<Self>),
    /// Select one of N+1 functions using N nondecreasing thresholds.
    /// Vanilla chooses the first function whose threshold is greater than input.
    IntervalSelect {
        input: Box<Self>,
        thresholds: Vec<f64>,
        functions: Vec<Box<Self>>,
    },
    ShiftedNoise {
        shift_x: Box<Self>,
        shift_y: Box<Self>,
        shift_z: Box<Self>,
        xz: f64,
        y: f64,
        name: String,
    },
    Invert(Box<Self>),
    Sub(Box<Self>, Box<Self>),
    Div(Box<Self>, Box<Self>),
    Negate(Box<Self>),
    Beardifier,
    DistanceToPoint {
        point: [i32; 3],
        metric: DistanceMetric,
    },
    Slice {
        axis: u8,
        coordinate: i32,
        input: Box<Self>,
    },
    /// `minecraft:find_top_surface` — returns the highest quantized Y where the
    /// inner `density` is positive, walking down from `upper_bound` in steps of
    /// `cell_height`, clamped at `lower_bound`. Returns a *height*, not a density.
    FindTopSurface {
        density: Box<Self>,
        upper_bound: Box<Self>,
        lower_bound: i32,
        cell_height: i32,
    },
    Y,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DistanceMetric {
    Euclidean,
    Manhattan,
    Chebyshev,
}

impl DistanceMetric {
    fn compute(self, x: f32, y: f32, z: f32) -> f32 {
        match self {
            Self::Euclidean => (x * x + y * y + z * z).sqrt(),
            Self::Manhattan => x.abs() + y.abs() + z.abs(),
            Self::Chebyshev => x.abs().max(y.abs()).max(z.abs()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EvaluationMode {
    /// DensityFunction.compute(SinglePointContext): marker nodes delegate.
    Raw,
    /// NoiseChunk's cell-cache fill phase (Mth.lerp3, X/Y/Z). This includes the
    /// final-density + Beardifier cache used by the aquifer and base-height scan.
    NoiseChunk,
    /// Live updateForY/X/Z phase, used by the noise ore-vein material functions.
    /// CacheAllInCell still computes its contents in the cell-cache fill phase.
    NoiseChunkMaterial,
}

#[derive(Debug, Clone, Copy)]
pub struct EvalContext {
    pub seed: i64,
    pub mode: EvaluationMode,
    /// Use the staged 26.3 noise schema/registry and asset bundle.
    pub v26_3: bool,
    pub cell_width: i32,
    pub cell_height: i32,
    /// Inclusive quart X/Z bounds of NoiseChunk's precomputed FlatCache grid.
    /// None uses direct evaluation, as a query outside that grid would.
    pub flat_cache_bounds: Option<[i32; 4]>,
    /// Blender hooks. The defaults are vanilla's empty Blender; callers that
    /// have legacy-chunk data can provide the three exact Blender operations.
    pub blend_alpha: fn(i32, i32) -> f64,
    pub blend_offset: fn(i32, i32) -> f64,
    pub blend_density: fn(i32, i32, i32, f64) -> f64,
}

fn empty_blend_alpha(_: i32, _: i32) -> f64 {
    1.0
}
fn empty_blend_offset(_: i32, _: i32) -> f64 {
    0.0
}
fn empty_blend_density(_: i32, _: i32, _: i32, noise: f64) -> f64 {
    noise
}

impl Default for EvalContext {
    fn default() -> Self {
        Self {
            seed: 0,
            mode: EvaluationMode::NoiseChunk,
            v26_3: false,
            cell_width: 4,
            cell_height: 8,
            flat_cache_bounds: None,
            blend_alpha: empty_blend_alpha,
            blend_offset: empty_blend_offset,
            blend_density: empty_blend_density,
        }
    }
}

impl EvalContext {
    pub fn with_noise_bounds(mut self, block_x: i32, block_z: i32, cell_count_xz: i32) -> Self {
        self.flat_cache_bounds = Some([
            block_x >> 2,
            block_z >> 2,
            (block_x + cell_count_xz * self.cell_width) >> 2,
            (block_z + cell_count_xz * self.cell_width) >> 2,
        ]);
        self
    }
}
type PointCacheKey = (usize, i64, EvaluationMode, u64, u64, u64);

thread_local! {
    // These caches are pure lookups by exact coordinate bits: the hash function
    // is invisible to generation results, and the workload performs tens of
    // millions of hits per chunk, so they use the fast deterministic hasher.
    static CACHE_ALL_IN_CELL: RefCell<FastMap<PointCacheKey, f64>> = RefCell::new(FastMap::default());
    static CACHE_2D: RefCell<FastMap<(usize, i64, EvaluationMode, i64, i64), f64>> =
        RefCell::new(FastMap::default());
    static FLAT_CACHE: RefCell<FastMap<usize, (i64, EvaluationMode, u64, u64, u64, f64)>> =
        RefCell::new(FastMap::default());
    // CacheOnce is keyed by the complete evaluation coordinate.  The previous
    // implementation intentionally bypassed this cache because a pointer-only
    // key returned a value from a different column/height.  Vanilla's cache
    // node may be sampled repeatedly at the same point by interpolated nodes;
    // retaining the full key is both safe and bit-for-bit transparent.
    static CACHE_ONCE: RefCell<FastMap<PointCacheKey, f64>> = RefCell::new(FastMap::default());
    static INTERPOLATED_CORNERS: RefCell<FastMap<PointCacheKey, [f64; 8]>> =
        RefCell::new(FastMap::default());
}

/// Drop every per-thread density cache. The worldgen calls this once per chunk
/// so the caches stay bounded to a single chunk's worth of samples instead of
/// growing without bound across the whole world (which leaked gigabytes of RAM).
///
/// `HashMap::clear` keeps the allocated capacity, so a single dense chunk could
/// still leave a multi-MB arena pinned in thread-local storage forever. When a
/// cache has ballooned past [`MAX_DENSITY_CACHE_ENTRIES`] buckets we drop it
/// outright so the arena is actually freed, not just emptied.
pub fn clear_density_caches() {
    macro_rules! clear {
        ($cache:ident) => {
            $cache.with(|c| {
                let mut cache = c.borrow_mut();
                cache.clear();
                if cache.capacity() > MAX_DENSITY_CACHE_ENTRIES {
                    *cache = FastMap::default();
                }
            });
        };
    }
    clear!(CACHE_ALL_IN_CELL);
    clear!(CACHE_2D);
    clear!(FLAT_CACHE);
    clear!(CACHE_ONCE);
    clear!(INTERPOLATED_CORNERS);
}

/// Bucket cap for a single thread-local density cache. The heaviest chunk
/// samples a few tens of thousands of points, so 2^18 buckets is a comfortable
/// ceiling; anything beyond that is a pathological growth we refuse to keep.
const MAX_DENSITY_CACHE_ENTRIES: usize = 1 << 18;

/// Total bucket capacity across every thread-local density cache, for
/// diagnostics and the bounded-cache soak test.
pub fn density_cache_capacity() -> usize {
    CACHE_ALL_IN_CELL.with(|c| c.borrow().capacity())
        + CACHE_2D.with(|c| c.borrow().capacity())
        + FLAT_CACHE.with(|c| c.borrow().capacity())
        + CACHE_ONCE.with(|c| c.borrow().capacity())
        + INTERPOLATED_CORNERS.with(|c| c.borrow().capacity())
}

#[cfg(test)]
pub(crate) fn density_cache_entries() -> [usize; 5] {
    [
        CACHE_ALL_IN_CELL.with(|c| c.borrow().len()),
        CACHE_2D.with(|c| c.borrow().len()),
        FLAT_CACHE.with(|c| c.borrow().len()),
        CACHE_ONCE.with(|c| c.borrow().len()),
        INTERPOLATED_CORNERS.with(|c| c.borrow().len()),
    ]
}

fn cache_all_in_cell(a: &DensityFunction, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
    // Native caches every block in the cell, not a single cell-corner value.
    let ctx = &EvalContext {
        mode: EvaluationMode::NoiseChunk,
        ..*ctx
    };
    let key = (
        a as *const DensityFunction as usize,
        ctx.seed,
        ctx.mode,
        x.to_bits(),
        y.to_bits(),
        z.to_bits(),
    );
    if let Some(value) = CACHE_ALL_IN_CELL.with(|cache| cache.borrow().get(&key).copied()) {
        return value;
    }
    let value = a.evaluate(x, y, z, ctx);
    CACHE_ALL_IN_CELL.with(|cache| {
        cache.borrow_mut().insert(key, value);
    });
    value
}

fn cache_2d(a: &DensityFunction, x: f64, z: f64, ctx: &EvalContext) -> f64 {
    let key = (
        a as *const DensityFunction as usize,
        ctx.seed,
        ctx.mode,
        x.to_bits() as i64,
        z.to_bits() as i64,
    );
    if let Some(value) = CACHE_2D.with(|cache| cache.borrow().get(&key).copied()) {
        return value;
    }
    let value = a.evaluate(x, 0., z, ctx);
    CACHE_2D.with(|cache| {
        cache.borrow_mut().insert(key, value);
    });
    value
}

// Keep quart-coordinate preparation inside the selected marker branch.
#[inline(never)]
fn flat_cache(a: &DensityFunction, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
    let qx = (x.floor() as i32) >> 2;
    let qz = (z.floor() as i32) >> 2;
    if !ctx
        .flat_cache_bounds
        .is_some_and(|[min_x, min_z, max_x, max_z]| {
            (min_x..=max_x).contains(&qx) && (min_z..=max_z).contains(&qz)
        })
    {
        return a.evaluate(x, y, z, ctx);
    }
    let x = (qx * 4) as f64;
    let z = (qz * 4) as f64;
    let key = (
        ctx.seed,
        ctx.mode,
        x.to_bits(),
        0.0f64.to_bits(),
        z.to_bits(),
    );
    if let Some(value) = FLAT_CACHE.with(|cache| {
        cache
            .borrow()
            .get(&(a as *const DensityFunction as usize))
            .filter(|entry| (entry.0, entry.1, entry.2, entry.3, entry.4) == key)
            .map(|entry| entry.5)
    }) {
        return value;
    }
    let value = a.evaluate(x, 0.0, z, ctx);
    FLAT_CACHE.with(|cache| {
        cache.borrow_mut().insert(
            a as *const DensityFunction as usize,
            (key.0, key.1, key.2, key.3, key.4, value),
        );
    });
    value
}

fn cache_once(a: &DensityFunction, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
    let key = (
        a as *const DensityFunction as usize,
        ctx.seed,
        ctx.mode,
        x.to_bits(),
        y.to_bits(),
        z.to_bits(),
    );
    if let Some(value) = CACHE_ONCE.with(|cache| cache.borrow().get(&key).copied()) {
        return value;
    }
    let value = a.evaluate(x, y, z, ctx);
    CACHE_ONCE.with(|cache| {
        cache.borrow_mut().insert(key, value);
    });
    value
}

impl DensityFunction {
    pub fn constant(v: f64) -> Self {
        Self::Constant(v)
    }
    pub fn evaluate(&self, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
        match self {
            Self::Reference(function) => function.evaluate(x, y, z, ctx),
            Self::Interpolated(a)
            | Self::InterpolatedSized { inner: a, .. }
            | Self::CacheAllInCell(a)
            | Self::Cache2d(a)
            | Self::FlatCache(a)
            | Self::CacheOnce(a)
                if ctx.mode == EvaluationMode::Raw =>
            {
                a.evaluate(x, y, z, ctx)
            }
            Self::Constant(v) => *v,
            Self::Noise { name, xz, y: ys } => {
                active_noise_registry(ctx.v26_3).sample(name, ctx.seed, x * xz, y * ys, z * xz)
            }
            Self::Add(a, b) => a.evaluate(x, y, z, ctx) + b.evaluate(x, y, z, ctx),
            Self::Mul(a, b) => a.evaluate(x, y, z, ctx) * b.evaluate(x, y, z, ctx),
            Self::Min(a, b) => a.evaluate(x, y, z, ctx).min(b.evaluate(x, y, z, ctx)),
            Self::Max(a, b) => a.evaluate(x, y, z, ctx).max(b.evaluate(x, y, z, ctx)),
            Self::Clamp(a, l, h) => a.evaluate(x, y, z, ctx).clamp(*l, *h),
            Self::Abs(a) => a.evaluate(x, y, z, ctx).abs(),
            Self::Square(a) => {
                let v = a.evaluate(x, y, z, ctx);
                v * v
            }
            Self::Cube(a) => {
                let v = a.evaluate(x, y, z, ctx);
                v * v * v
            }
            Self::Lerp { alpha, min, max } => {
                let a = alpha.evaluate(x, y, z, ctx);
                let lo = min.evaluate(x, y, z, ctx);
                lo + (max.evaluate(x, y, z, ctx) - lo) * a
            }
            Self::Range {
                input,
                min,
                max,
                when_in,
                when_out,
            } => {
                let v = input.evaluate(x, y, z, ctx);
                // `range_choice` uses an inclusive lower bound and an
                // exclusive upper bound (`max_exclusive` in the datapack).
                if v >= *min && v < *max {
                    when_in.evaluate(x, y, z, ctx)
                } else {
                    when_out.evaluate(x, y, z, ctx)
                }
            }
            Self::YGradient {
                from,
                to,
                from_value,
                to_value,
            } => {
                let t = (y - *from as f64) / (*to as f64 - *from as f64);
                noise_perlin::clamped_lerp(t, *from_value, *to_value)
            }
            Self::Spline { coordinate, points } => {
                let cx = coordinate.evaluate(x, y, z, ctx);
                spline(points, cx, x, y, z, ctx)
            }
            Self::Squeeze(a) => squeeze(a.evaluate(x, y, z, ctx)),
            Self::Interpolated(a) => interpolate(a, x, y, z, ctx),
            Self::InterpolatedSized {
                inner,
                cell_width,
                cell_height,
            } => interpolate_sized(inner, *cell_width, *cell_height, x, y, z, ctx),
            Self::BlendDensity(a) => blend_density(a, x, y, z, ctx),
            Self::CacheAllInCell(a) => cache_all_in_cell(a, x, y, z, ctx),
            Self::Cache2d(a) => cache_2d(a, x, z, ctx),
            Self::FlatCache(a) => flat_cache(a, x, y, z, ctx),
            Self::CacheOnce(a) => cache_once(a, x, y, z, ctx),
            Self::NoOp(a) => a.evaluate(x, y, z, ctx),
            Self::QuarterNegative(a) => {
                let v = a.evaluate(x, y, z, ctx);
                if v < 0.0 {
                    v * 0.25
                } else {
                    v
                }
            }
            Self::HalfNegative(a) => {
                let v = a.evaluate(x, y, z, ctx);
                if v < 0.0 {
                    v * 0.5
                } else {
                    v
                }
            }
            Self::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let v = input.evaluate(x, y, z, ctx);
                let index = thresholds
                    .iter()
                    .position(|threshold| v < *threshold)
                    .unwrap_or(thresholds.len());
                functions[index].evaluate(x, y, z, ctx)
            }
            Self::ShiftedNoise {
                shift_x,
                shift_y,
                shift_z,
                xz,
                y: ys,
                name,
            } => {
                let sx = shift_x.evaluate(x, y, z, ctx);
                let sy = shift_y.evaluate(x, y, z, ctx);
                let sz = shift_z.evaluate(x, y, z, ctx);
                active_noise_registry(ctx.v26_3).sample(
                    name,
                    ctx.seed,
                    x * xz + sx,
                    y * ys + sy,
                    z * xz + sz,
                )
            }
            // Vanilla's empty Blender reports alpha=1 and offset=0.  The
            // actual non-empty Blender is supplied by EvalContext hooks.
            Self::BlendOffset(_) => blend_2d(ctx.blend_offset, x, z),
            Self::BlendAlpha(_) => blend_2d(ctx.blend_alpha, x, z),
            Self::ShiftA(name) => {
                // `ShiftA.compute` = `compute(x, 0, z)`.
                active_noise_registry(ctx.v26_3).sample(name, ctx.seed, x * 0.25, 0., z * 0.25)
                    * 4.0
            }
            Self::ShiftB(name) => {
                // `ShiftB.compute` = `compute(z, x, 0)` — the x/z arguments are
                // swapped relative to ShiftA.
                active_noise_registry(ctx.v26_3).sample(name, ctx.seed, z * 0.25, x * 0.25, 0.)
                    * 4.0
            }
            Self::WeirdScaledSampler {
                input,
                noise,
                rarity_mapper,
            } => {
                let scale = rarity_mapper.scale(input.evaluate(x, y, z, ctx));
                scale
                    * active_noise_registry(ctx.v26_3)
                        .sample(noise, ctx.seed, x / scale, y / scale, z / scale)
                        .abs()
            }
            Self::EndIslands => 0.,
            Self::OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear,
            } => blended_noise(ctx.seed, *xz_scale, *y_scale, *xz_factor, *y_factor, *smear)
                .compute(x, y, z),
            Self::Invert(a) => -a.evaluate(x, y, z, ctx),
            Self::Sub(a, b) => a.evaluate(x, y, z, ctx) - b.evaluate(x, y, z, ctx),
            Self::Div(a, b) => a.evaluate(x, y, z, ctx) / b.evaluate(x, y, z, ctx),
            Self::Negate(a) => -a.evaluate(x, y, z, ctx),
            Self::Beardifier => 0.0,
            Self::DistanceToPoint { point, metric } => metric.compute(
                (point[0] as f64 - x) as f32,
                (point[1] as f64 - y) as f32,
                (point[2] as f64 - z) as f32,
            ) as f64,
            Self::Slice {
                axis,
                coordinate,
                input,
            } => match axis {
                0 => input.evaluate(*coordinate as f64, y, z, ctx),
                1 => input.evaluate(x, *coordinate as f64, z, ctx),
                _ => input.evaluate(x, y, *coordinate as f64, ctx),
            },
            Self::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                // Vanilla `FindTopSurface.compute`: quantize the upper bound down
                // to a `cell_height` multiple, then walk down testing `density`.
                let ub = upper_bound.evaluate(x, y, z, ctx);
                let top_y = (ub / *cell_height as f64).floor() * *cell_height as f64;
                if top_y <= *lower_bound as f64 {
                    return *lower_bound as f64;
                }
                let mut block_y = top_y as i32;
                while block_y >= *lower_bound {
                    if density.evaluate(x, block_y as f64, z, ctx) > 0.0 {
                        return block_y as f64;
                    }
                    block_y -= *cell_height;
                }
                *lower_bound as f64
            }
            Self::Y => y,
            Self::Unknown => 0.,
        }
    }
}

// Outlining prevents coordinate rounding from being hoisted above node dispatch.
#[inline(never)]
fn blend_2d(hook: fn(i32, i32) -> f64, x: f64, z: f64) -> f64 {
    hook(x.floor() as i32, z.floor() as i32)
}

#[inline(never)]
fn blend_density(a: &DensityFunction, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
    let noise = a.evaluate(x, y, z, ctx);
    (ctx.blend_density)(
        (x / 4.).floor() as i32,
        (y / 8.).floor() as i32,
        (z / 4.).floor() as i32,
        noise,
    )
}

#[inline]
fn squeeze(value: f64) -> f64 {
    let v = value.clamp(-1., 1.);
    v / 2. - v * v * v / 24.
}

/// Cache the seeded BlendedNoise for the complete codec configuration.
#[inline(never)]
fn blended_noise(
    seed: i64,
    xz_scale: f64,
    y_scale: f64,
    xz_factor: f64,
    y_factor: f64,
    smear: f64,
) -> &'static noise_perlin::BlendedNoise {
    use std::sync::Mutex;
    static BLENDED: OnceLock<Mutex<FastMap<([u64; 5], i64), &'static noise_perlin::BlendedNoise>>> =
        OnceLock::new();
    let cache = BLENDED.get_or_init(|| Mutex::new(FastMap::default()));
    let mut guard = cache.lock().unwrap();
    // Exact bits identify the complete configuration; the hash function itself is
    // not observable, so this lookup uses the fast hasher.
    let key = (
        [
            xz_scale.to_bits(),
            y_scale.to_bits(),
            xz_factor.to_bits(),
            y_factor.to_bits(),
            smear.to_bits(),
        ],
        seed,
    );
    guard.entry(key).or_insert_with(|| {
        Box::leak(Box::new(noise_perlin::BlendedNoise::for_world(
            seed, xz_scale, y_scale, xz_factor, y_factor, smear,
        )))
    })
}

// Avoid imposing this branch's register-heavy frame on every scalar node.
#[inline(never)]
fn interpolate(inner: &DensityFunction, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
    interpolate_with_cell(inner, ctx.cell_width, ctx.cell_height, x, y, z, ctx)
}

#[inline(never)]
fn interpolate_sized(
    inner: &DensityFunction,
    cell_width: i32,
    cell_height: i32,
    x: f64,
    y: f64,
    z: f64,
    ctx: &EvalContext,
) -> f64 {
    let cw = cell_width.max(1);
    let ch = cell_height.max(1);
    if cw == ctx.cell_width.max(1) && ch == ctx.cell_height.max(1) {
        return interpolate_with_cell(inner, cw, ch, x, y, z, ctx);
    }
    let cwf = cw as f64;
    let chf = ch as f64;
    let x0 = (x / cwf).floor() * cwf;
    let y0 = (y / chf).floor() * chf;
    let z0 = (z / cwf).floor() * cwf;
    let sx = ((x - x0) / cwf).clamp(0., 1.);
    let sy = ((y - y0) / chf).clamp(0., 1.);
    let sz = ((z - z0) / cwf).clamp(0., 1.);
    let corners = [
        cache_once(inner, x0, y0, z0, ctx),
        cache_once(inner, x0 + cwf, y0, z0, ctx),
        cache_once(inner, x0, y0 + chf, z0, ctx),
        cache_once(inner, x0 + cwf, y0 + chf, z0, ctx),
        cache_once(inner, x0, y0, z0 + cwf, ctx),
        cache_once(inner, x0 + cwf, y0, z0 + cwf, ctx),
        cache_once(inner, x0, y0 + chf, z0 + cwf, ctx),
        cache_once(inner, x0 + cwf, y0 + chf, z0 + cwf, ctx),
    ];
    interpolate_corners(corners, [sx, sy, sz], ctx.mode)
}

#[inline(never)]
fn interpolate_with_cell(
    inner: &DensityFunction,
    cell_width: i32,
    cell_height: i32,
    x: f64,
    y: f64,
    z: f64,
    ctx: &EvalContext,
) -> f64 {
    let cw = cell_width.max(1) as f64;
    let ch = cell_height.max(1) as f64;
    let x0 = (x / cw).floor() * cw;
    let y0 = (y / ch).floor() * ch;
    let z0 = (z / cw).floor() * cw;
    let tx = ((x - x0) / cw).clamp(0., 1.);
    let ty = ((y - y0) / ch).clamp(0., 1.);
    let tz = ((z - z0) / cw).clamp(0., 1.);
    // NoiseChunk fills its final-density CacheAllInCell via Mth.lerp3 (X/Y/Z).
    // Its later updateForY/X/Z path has a different rounding order.
    let sx = tx;
    let sy = ty;
    let sz = tz;
    let key = (
        inner as *const DensityFunction as usize,
        ctx.seed,
        ctx.mode,
        x0.to_bits(),
        y0.to_bits(),
        z0.to_bits(),
    );
    let corners = if let Some(corners) =
        INTERPOLATED_CORNERS.with(|cache| cache.borrow().get(&key).copied())
    {
        corners
    } else {
        // Adjacent cells share exact vertices within the same evaluation scope.
        let corners = [
            cache_once(inner, x0, y0, z0, ctx),
            cache_once(inner, x0 + cw, y0, z0, ctx),
            cache_once(inner, x0, y0 + ch, z0, ctx),
            cache_once(inner, x0 + cw, y0 + ch, z0, ctx),
            cache_once(inner, x0, y0, z0 + cw, ctx),
            cache_once(inner, x0 + cw, y0, z0 + cw, ctx),
            cache_once(inner, x0, y0 + ch, z0 + cw, ctx),
            cache_once(inner, x0 + cw, y0 + ch, z0 + cw, ctx),
        ];
        INTERPOLATED_CORNERS.with(|cache| {
            cache.borrow_mut().insert(key, corners);
        });
        corners
    };
    interpolate_corners(corners, [sx, sy, sz], ctx.mode)
}

#[inline]
fn interpolate_corners(corners: [f64; 8], [sx, sy, sz]: [f64; 3], mode: EvaluationMode) -> f64 {
    let [c000, c100, c010, c110, c001, c101, c011, c111] = corners;
    if mode == EvaluationMode::NoiseChunkMaterial {
        // Material interpolators retain the scalar updateForY, updateForX,
        // updateForZ result. Reusing lerp3's X/Y/Z changes low bits.
        let y00 = c000 + (c010 - c000) * sy;
        let y10 = c100 + (c110 - c100) * sy;
        let y01 = c001 + (c011 - c001) * sy;
        let y11 = c101 + (c111 - c101) * sy;
        let z0v = y00 + (y10 - y00) * sx;
        let z1v = y01 + (y11 - y01) * sx;
        return z0v + (z1v - z0v) * sz;
    }
    let x00 = c000 + (c100 - c000) * sx;
    let x10 = c010 + (c110 - c010) * sx;
    let x01 = c001 + (c101 - c001) * sx;
    let x11 = c011 + (c111 - c011) * sx;
    let y0v = x00 + (x10 - x00) * sy;
    let y1v = x01 + (x11 - x01) * sy;
    y0v + (y1v - y0v) * sz
}

fn spline(
    p: &[(f64, Box<DensityFunction>, f64)],
    cx: f64,
    x: f64,
    y: f64,
    z: f64,
    ctx: &EvalContext,
) -> f64 {
    if p.is_empty() {
        return 0.;
    }
    // CubicSpline is a BoundedFloatFunction: knots, nested values, coordinates
    // and every intermediate operation are float, widened only at the boundary.
    let cx = cx as f32;
    let at = |i: usize| p[i].1.evaluate(x, y, z, ctx) as f32;
    let upper = p.partition_point(|point| cx >= point.0 as f32);
    if upper == 0 || upper == p.len() {
        let i = if upper == 0 { 0 } else { p.len() - 1 };
        let value = at(i);
        let derivative = p[i].2 as f32;
        return if derivative == 0.0 {
            value as f64
        } else {
            (value + derivative * (cx - p[i].0 as f32)) as f64
        };
    }
    let i = upper - 1;
    let x0 = p[i].0 as f32;
    let x1 = p[i + 1].0 as f32;
    let t = (cx - x0) / (x1 - x0);
    let y0 = at(i);
    let y1 = at(i + 1);
    let q0 = p[i].2 as f32 * (x1 - x0) - (y1 - y0);
    let q1 = -(p[i + 1].2 as f32) * (x1 - x0) + (y1 - y0);
    (noise_perlin::lerp_f32(t, y0, y1) + t * (1.0 - t) * noise_perlin::lerp_f32(t, q0, q1)) as f64
}

#[derive(Debug, Clone)]
enum J {
    N(f64),
    S(String),
    A(Vec<J>),
    O(HashMap<String, J>),
    True,
    False,
    Null,
}
struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}
impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1
        }
    }
    fn val(&mut self) -> Result<J, String> {
        self.ws();
        if self.i >= self.s.len() {
            return Err("unexpected eof".into());
        }
        match self.s[self.i] {
            b'{' => self.obj(),
            b'[' => self.arr(),
            b'"' => self.string().map(J::S),
            b't' => {
                self.i += 4;
                Ok(J::True)
            }
            b'f' => {
                self.i += 5;
                Ok(J::False)
            }
            b'n' => {
                self.i += 4;
                Ok(J::Null)
            }
            _ => self.number().map(J::N),
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let st = self.i;
        let mut out = String::new();
        while self.i < self.s.len() {
            match self.s[self.i] {
                b'"' => {
                    out.push_str(std::str::from_utf8(&self.s[st..self.i]).map_err(|_| "utf8")?);
                    self.i += 1;
                    return Ok(out);
                }
                b'\\' => {
                    out.push_str(std::str::from_utf8(&self.s[st..self.i]).map_err(|_| "utf8")?);
                    self.i += 1;
                    if self.i >= self.s.len() {
                        break;
                    }
                    out.push(self.s[self.i] as char);
                    self.i += 1
                }
                _ => self.i += 1,
            }
        }
        Err("unterminated string".into())
    }
    fn number(&mut self) -> Result<f64, String> {
        let st = self.i;
        while self.i < self.s.len() && b"-+.0123456789eE".contains(&self.s[self.i]) {
            self.i += 1
        }
        std::str::from_utf8(&self.s[st..self.i])
            .map_err(|_| "number")?
            .parse()
            .map_err(|_| "number".into())
    }
    fn arr(&mut self) -> Result<J, String> {
        self.i += 1;
        let mut a = Vec::new();
        loop {
            self.ws();
            if self.s.get(self.i) == Some(&b']') {
                self.i += 1;
                break;
            }
            a.push(self.val()?);
            self.ws();
            if self.s.get(self.i) == Some(&b',') {
                self.i += 1
            } else if self.s.get(self.i) != Some(&b']') {
                return Err("array separator".into());
            }
        }
        Ok(J::A(a))
    }
    fn obj(&mut self) -> Result<J, String> {
        self.i += 1;
        let mut o = HashMap::new();
        loop {
            self.ws();
            if self.s.get(self.i) == Some(&b'}') {
                self.i += 1;
                break;
            }
            let k = self.string()?;
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return Err("object colon".into());
            }
            self.i += 1;
            o.insert(k, self.val()?);
            self.ws();
            if self.s.get(self.i) == Some(&b',') {
                self.i += 1
            } else if self.s.get(self.i) != Some(&b'}') {
                return Err("object separator".into());
            }
        }
        Ok(J::O(o))
    }
}
fn num(o: &HashMap<String, J>, k: &str, d: f64) -> f64 {
    match o.get(k) {
        Some(J::N(v)) => *v,
        _ => d,
    }
}
struct FunctionParser<'a> {
    load: &'a mut dyn FnMut(&str) -> Result<String, String>,
    references: FastMap<String, Arc<DensityFunction>>,
    resolving: Vec<String>,
    historical_26_1: bool,
}

impl<'a> FunctionParser<'a> {
    fn new(load: &'a mut dyn FnMut(&str) -> Result<String, String>) -> Self {
        Self {
            load,
            references: FastMap::default(),
            resolving: Vec::new(),
            historical_26_1: false,
        }
    }

    fn parse(&mut self, input: &str) -> Result<DensityFunction, String> {
        let mut json = Parser {
            s: input.as_bytes(),
            i: 0,
        };
        let value = json.val()?;
        json.ws();
        if json.i != json.s.len() {
            return Err("trailing density-function JSON".into());
        }
        parse_value(&value, self)
    }

    fn boxed(&mut self, value: Option<&J>) -> Result<DensityFunction, String> {
        value
            .map(|value| parse_value(value, self))
            .transpose()
            .map(|value| value.unwrap_or(DensityFunction::Constant(0.)))
    }

    fn reference(&mut self, name: &str) -> Result<DensityFunction, String> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        if let Some(function) = self.references.get(name) {
            return Ok(DensityFunction::Reference(Arc::clone(function)));
        }
        if let Some(start) = self.resolving.iter().position(|entry| entry == name) {
            let mut cycle = self.resolving[start..].to_vec();
            cycle.push(name.to_owned());
            return Err(format!(
                "cyclic density function reference: {}",
                cycle.join(" -> ")
            ));
        }
        self.resolving.push(name.to_owned());
        let result = (|| {
            let input = (self.load)(&format!("density_function/{name}.json"))?;
            self.parse(&input)
        })();
        self.resolving.pop();
        let function = Arc::new(result?);
        self.references
            .insert(name.to_owned(), Arc::clone(&function));
        Ok(DensityFunction::Reference(function))
    }
}

fn parse_value(v: &J, parser: &mut FunctionParser<'_>) -> Result<DensityFunction, String> {
    Ok(match v {
        J::N(n) if n.is_finite() && (-1_000_000.0..=1_000_000.0).contains(n) => {
            DensityFunction::Constant(*n)
        }
        J::S(s) => parser.reference(s)?,
        J::O(o) => {
            let typ = match o.get("type") {
                Some(J::S(s)) => s.as_str(),
                _ if o.contains_key("coordinate") && o.contains_key("points") => "minecraft:spline",
                _ => "",
            };
            match typ {
                "minecraft:constant" => DensityFunction::Constant(num(o, "value", 0.)),
                "minecraft:add" => DensityFunction::Add(
                    Box::new(parser.boxed(o.get("left").or_else(|| o.get("argument1")))?),
                    Box::new(parser.boxed(o.get("right").or_else(|| o.get("argument2")))?),
                ),
                "minecraft:sub" => DensityFunction::Sub(
                    Box::new(parser.boxed(o.get("left").or_else(|| o.get("argument1")))?),
                    Box::new(parser.boxed(o.get("right").or_else(|| o.get("argument2")))?),
                ),
                "minecraft:mul" => DensityFunction::Mul(
                    Box::new(
                        parser.boxed(
                            o.get("left")
                                .or_else(|| o.get("argument1"))
                                .or_else(|| o.get("a")),
                        )?,
                    ),
                    Box::new(
                        parser.boxed(
                            o.get("right")
                                .or_else(|| o.get("argument2"))
                                .or_else(|| o.get("b")),
                        )?,
                    ),
                ),
                "minecraft:div" => DensityFunction::Div(
                    Box::new(parser.boxed(o.get("left").or_else(|| o.get("argument1")))?),
                    Box::new(parser.boxed(o.get("right").or_else(|| o.get("argument2")))?),
                ),
                "minecraft:min" => DensityFunction::Min(
                    Box::new(parser.boxed(o.get("left").or_else(|| o.get("argument1")))?),
                    Box::new(parser.boxed(o.get("right").or_else(|| o.get("argument2")))?),
                ),
                "minecraft:max" => DensityFunction::Max(
                    Box::new(parser.boxed(o.get("left").or_else(|| o.get("argument1")))?),
                    Box::new(parser.boxed(o.get("right").or_else(|| o.get("argument2")))?),
                ),
                "minecraft:abs" => DensityFunction::Abs(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:square" => DensityFunction::Square(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:cube" => DensityFunction::Cube(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:negate" => DensityFunction::Negate(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:lerp" => DensityFunction::Lerp {
                    alpha: Box::new(parser.boxed(o.get("alpha"))?),
                    min: Box::new(parser.boxed(o.get("first").or_else(|| o.get("min")))?),
                    max: Box::new(parser.boxed(o.get("second").or_else(|| o.get("max")))?),
                },
                "minecraft:clamp" => DensityFunction::Clamp(
                    Box::new(parser.boxed(o.get("input").or_else(|| o.get("argument")))?),
                    num(o, "min", 0.),
                    num(o, "max", 0.),
                ),
                "minecraft:y_clamped_gradient" | "minecraft:gradient" => {
                    if typ == "minecraft:gradient"
                        && !matches!(o.get("axis"), Some(J::S(axis)) if axis == "y")
                    {
                        return Err("BCore currently supports only the 26.3 y gradient axis".into());
                    }
                    DensityFunction::YGradient {
                        from: num(
                            o,
                            if typ == "minecraft:gradient" {
                                "from_coordinate"
                            } else {
                                "from_y"
                            },
                            0.,
                        ) as i32,
                        to: num(
                            o,
                            if typ == "minecraft:gradient" {
                                "to_coordinate"
                            } else {
                                "to_y"
                            },
                            0.,
                        ) as i32,
                        from_value: num(o, "from_value", 0.),
                        to_value: num(o, "to_value", 0.),
                    }
                }
                "minecraft:y" => DensityFunction::Y,
                "minecraft:cache_once" => DensityFunction::CacheOnce(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:squeeze" => DensityFunction::Squeeze(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:blend_density" => DensityFunction::BlendDensity(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:spline" => {
                    // Vanilla nests the spline under "spline": {coordinate, points}.
                    let spline_obj = match o.get("spline") {
                        Some(J::O(so)) => so,
                        _ => o,
                    };
                    let coordinate = parser.boxed(spline_obj.get("coordinate"))?;
                    let mut p = Vec::new();
                    if let Some(J::A(a)) = spline_obj.get("points") {
                        for q in a {
                            if let J::O(pt) = q {
                                p.push((
                                    num(pt, "location", 0.),
                                    Box::new(parser.boxed(pt.get("value"))?),
                                    num(pt, "derivative", 0.),
                                ));
                            } else if let J::A(v) = q {
                                if v.len() >= 3 {
                                    p.push((
                                        asnum(&v[0]),
                                        Box::new(parser.boxed(Some(&v[1]))?),
                                        asnum(&v[2]),
                                    ))
                                }
                            }
                        }
                    }
                    DensityFunction::Spline {
                        coordinate: Box::new(coordinate),
                        points: p,
                    }
                }
                "minecraft:noise" => {
                    let name = match o.get("noise") {
                        Some(J::S(s)) => s.clone(),
                        _ => String::new(),
                    };
                    if o.get("shift_x").is_some() || o.get("shift_z").is_some() {
                        let shift_x = Box::new(parser.boxed(o.get("shift_x"))?);
                        let shift_z = Box::new(parser.boxed(o.get("shift_z"))?);
                        let shift_y = Box::new(DensityFunction::Constant(0.0));
                        DensityFunction::ShiftedNoise {
                            shift_x,
                            shift_y,
                            shift_z,
                            xz: num(o, "xz_scale", 1.),
                            y: num(o, "y_scale", 1.),
                            name,
                        }
                    } else {
                        DensityFunction::Noise {
                            name,
                            xz: num(o, "xz_scale", 1.),
                            y: num(o, "y_scale", 1.),
                        }
                    }
                }
                "minecraft:interpolated" => {
                    let inner =
                        Box::new(parser.boxed(o.get("input").or_else(|| o.get("argument")))?);
                    let cell_width = num(o, "cell_size_xz", 4.) as i32;
                    let cell_height = num(o, "cell_size_y", 8.) as i32;
                    if cell_width == 4 && cell_height == 8 {
                        DensityFunction::Interpolated(inner)
                    } else {
                        DensityFunction::InterpolatedSized {
                            inner,
                            cell_width,
                            cell_height,
                        }
                    }
                }
                "minecraft:shift_a" => {
                    DensityFunction::ShiftA(match o.get("noise").or_else(|| o.get("argument")) {
                        Some(J::S(s)) => s.clone(),
                        _ => String::new(),
                    })
                }
                "minecraft:shift_b" => {
                    DensityFunction::ShiftB(match o.get("noise").or_else(|| o.get("argument")) {
                        Some(J::S(s)) => s.clone(),
                        _ => String::new(),
                    })
                }
                "minecraft:cache_2d" => DensityFunction::Cache2d(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:cache_all_in_cell" => DensityFunction::CacheAllInCell(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:flat_cache" => DensityFunction::FlatCache(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                // 26.3 unified `cache` is a 3D per-point sampler cache, not the
                // legacy 2D quart-keyed `flat_cache`.
                "minecraft:cache" => DensityFunction::CacheOnce(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:blend_offset" => DensityFunction::BlendOffset(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:blend_alpha" => DensityFunction::BlendAlpha(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:weird_scaled_sampler" if parser.historical_26_1 => {
                    DensityFunction::WeirdScaledSampler {
                        input: Box::new(parser.boxed(o.get("input"))?),
                        noise: match o.get("noise") {
                            Some(J::S(s)) => s.clone(),
                            _ => String::new(),
                        },
                        rarity_mapper: match o.get("rarity_value_mapper").and_then(|v| match v {
                            J::S(s) => Some(s.as_str()),
                            _ => None,
                        }) {
                            Some("type_2") => RarityMapper::Caves,
                            _ => RarityMapper::Tunnels,
                        },
                    }
                }
                "minecraft:end_islands" | "minecraft:end_outer_islands" => {
                    DensityFunction::EndIslands
                }
                "minecraft:beardifier" => DensityFunction::Beardifier,
                "minecraft:distance_to_point" => {
                    let point = match o.get("point") {
                        Some(J::A(values)) if values.len() == 3 => [
                            asnum(&values[0]) as i32,
                            asnum(&values[1]) as i32,
                            asnum(&values[2]) as i32,
                        ],
                        _ => return Err("invalid distance_to_point point".into()),
                    };
                    let metric = match o.get("metric") {
                        Some(J::S(s)) if s == "euclidean" => DistanceMetric::Euclidean,
                        Some(J::S(s)) if s == "manhattan" => DistanceMetric::Manhattan,
                        Some(J::S(s)) if s == "chebyshev" => DistanceMetric::Chebyshev,
                        _ => return Err("invalid distance_to_point metric".into()),
                    };
                    DensityFunction::DistanceToPoint { point, metric }
                }
                "minecraft:slice" => {
                    let axis = match o.get("axis") {
                        Some(J::S(s)) if s == "x" => 0,
                        Some(J::S(s)) if s == "y" => 1,
                        Some(J::S(s)) if s == "z" => 2,
                        _ => return Err("invalid slice axis".into()),
                    };
                    DensityFunction::Slice {
                        axis,
                        coordinate: num(o, "coordinate", 0.) as i32,
                        input: Box::new(
                            parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                        ),
                    }
                }
                "minecraft:old_blended_noise" => DensityFunction::OldBlendedNoise {
                    xz_scale: num(o, "xz_scale", 0.25),
                    y_scale: num(o, "y_scale", 0.125),
                    xz_factor: num(o, "xz_factor", 80.),
                    y_factor: num(o, "y_factor", 160.),
                    smear: num(o, "smear_scale_multiplier", 8.),
                },
                "minecraft:no_op" => DensityFunction::NoOp(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:quarter_negative" => DensityFunction::QuarterNegative(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:half_negative" => DensityFunction::HalfNegative(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:range_choice" => DensityFunction::Range {
                    input: Box::new(parser.boxed(o.get("input"))?),
                    min: num(o, "min_inclusive", 0.),
                    max: num(o, "max_exclusive", 0.),
                    when_in: Box::new(parser.boxed(o.get("when_in_range"))?),
                    when_out: Box::new(parser.boxed(o.get("when_out_of_range"))?),
                },
                "minecraft:interval_select" => {
                    let input = parse_value(
                        o.get("input").ok_or("missing interval-select input")?,
                        parser,
                    )?;
                    let thresholds = match o.get("thresholds") {
                        Some(J::A(a)) => a
                            .iter()
                            .map(|value| match value {
                                J::N(number) if number.is_finite() && (-1_000_000.0..=1_000_000.0).contains(number) => Ok(*number),
                                _ => Err("interval-select thresholds must be numbers in -1000000..=1000000".to_owned()),
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                        _ => return Err("missing or invalid interval-select thresholds".into()),
                    };
                    let functions = match o.get("functions") {
                        Some(J::A(a)) => a
                            .iter()
                            .map(|v| parse_value(v, parser).map(Box::new))
                            .collect::<Result<Vec<_>, _>>()?,
                        _ => return Err("missing or invalid interval-select functions".into()),
                    };
                    if functions.len() < 2 || thresholds.len() != functions.len() - 1 {
                        return Err("interval-select requires N thresholds and N+1 functions, at least two functions".into());
                    }
                    if thresholds
                        .windows(2)
                        .any(|pair| pair[0].total_cmp(&pair[1]).is_gt())
                    {
                        return Err(
                            "interval-select thresholds must be ordered from smallest to largest"
                                .into(),
                        );
                    }
                    DensityFunction::IntervalSelect {
                        input: Box::new(input),
                        thresholds,
                        functions,
                    }
                }
                "minecraft:shifted_noise" => DensityFunction::ShiftedNoise {
                    shift_x: Box::new(parser.boxed(o.get("shift_x"))?),
                    shift_y: Box::new(parser.boxed(o.get("shift_y"))?),
                    shift_z: Box::new(parser.boxed(o.get("shift_z"))?),
                    xz: num(o, "xz_scale", 1.),
                    y: num(o, "y_scale", 1.),
                    name: match o.get("noise") {
                        Some(J::S(s)) => s.clone(),
                        _ => String::new(),
                    },
                },
                "minecraft:invert" => DensityFunction::Invert(Box::new(
                    parser.boxed(o.get("input").or_else(|| o.get("argument")))?,
                )),
                "minecraft:find_top_surface" => DensityFunction::FindTopSurface {
                    density: Box::new(parser.boxed(o.get("density"))?),
                    upper_bound: Box::new(parser.boxed(o.get("upper_bound"))?),
                    lower_bound: num(o, "lower_bound", 0.) as i32,
                    cell_height: num(o, "cell_height", 8.) as i32,
                },
                _ => return Err(format!("unknown density-function type {typ}")),
            }
        }
        _ => return Err("expected a density-function object, reference or number".into()),
    })
}
fn asnum(v: &J) -> f64 {
    match v {
        J::N(n) => *n,
        _ => 0.,
    }
}
/// Parse one density-function JSON object, numeric constant or named reference.
/// Named definitions share identity only within this call. Missing assets,
/// malformed referenced JSON and cycles return errors without a global cache.
pub fn parse_json(input: &str) -> Result<DensityFunction, String> {
    let mut load = |path: &str| crate::assets::load(path).map(|value| value.to_string());
    FunctionParser::new(&mut load).parse(input)
}

/// Parse a density document using the staged 26.3 bundle and 26.3 noise schema.
pub fn parse_json_26_3(input: &str) -> Result<DensityFunction, String> {
    let mut load = |path: &str| crate::assets::load_26_3(path).map(|value| value.to_string());
    FunctionParser::new(&mut load).parse(input)
}

/// Resolve a 26.3 noise router field through the staged 26.3 bundle.
pub fn parse_router_26_3(settings: &str, field: &str) -> Result<DensityFunction, String> {
    let settings = crate::assets::load_26_3(&format!("noise_settings/{settings}.json"))?;
    let function = settings["noise_router"]
        .get(field)
        .ok_or_else(|| format!("unknown noise router field {field}"))?;
    parse_json_26_3(&function.to_string())
}

/// Replay a density document against explicitly supplied 26.1 assets. The
/// historical codec and loader never replace the live target's bundled inputs.
pub fn parse_historical_26_1_json(
    input: &str,
    assets: &std::collections::BTreeMap<String, serde_json::Value>,
) -> Result<DensityFunction, String> {
    let mut load = |path: &str| {
        assets
            .get(path)
            .map(serde_json::Value::to_string)
            .ok_or_else(|| format!("missing historical density asset {path}"))
    };
    let mut parser = FunctionParser::new(&mut load);
    parser.historical_26_1 = true;
    parser.parse(input)
}
/// Evaluate a parsed function at block coordinates.
pub fn evaluate(f: &DensityFunction, x: f64, y: f64, z: f64, ctx: &EvalContext) -> f64 {
    f.evaluate(x, y, z, ctx)
}

#[cfg(test)]
#[path = "density_sharing_tests.rs"]
mod sharing_tests;

#[cfg(test)]
#[path = "density_corner_tests.rs"]
mod corner_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn constants_and_arithmetic() {
        let f = parse_json(
            r#"{"type":"minecraft:add","argument1":{"type":"minecraft:constant","value":2},"argument2":{"type":"minecraft:square","argument":{"type":"minecraft:constant","value":3}}}"#,
        )
        .unwrap();
        assert_eq!(f.evaluate(0., 0., 0., &Default::default()), 11.);
    }
    #[test]
    fn range_choice_upper_bound_is_exclusive() {
        let f = DensityFunction::Range {
            input: Box::new(DensityFunction::Constant(1.0)),
            min: 0.0,
            max: 1.0,
            when_in: Box::new(DensityFunction::Constant(7.0)),
            when_out: Box::new(DensityFunction::Constant(-3.0)),
        };
        assert_eq!(f.evaluate(0., 0., 0., &Default::default()), -3.0);
    }

    #[test]
    fn gradient() {
        let f = DensityFunction::YGradient {
            from: 0,
            to: 10,
            from_value: -1.,
            to_value: 1.,
        };
        assert_eq!(f.evaluate(0., 5., 0., &Default::default()), 0.);
    }

    #[test]
    fn vanilla_blend_markers_match_empty_blender() {
        let ctx = EvalContext::default();
        let alpha = parse_json(r#"{"type":"minecraft:blend_alpha"}"#).unwrap();
        let offset = parse_json(r#"{"type":"minecraft:blend_offset"}"#).unwrap();
        let density = parse_json(
            r#"{"type":"minecraft:blend_density","argument":{"type":"minecraft:constant","value":2.5}}"#,
        )
        .unwrap();
        assert_eq!(alpha.evaluate(13., 37., -9., &ctx), 1.0);
        assert_eq!(offset.evaluate(13., 37., -9., &ctx), 0.0);
        assert_eq!(density.evaluate(13., 37., -9., &ctx), 2.5);
    }

    #[test]
    fn parses_26_3_cache_and_y_gradient_names() {
        let cache = parse_json(
            r#"{"type":"minecraft:cache","input":{"type":"minecraft:constant","value":2}}"#,
        )
        .unwrap();
        assert_eq!(cache.evaluate(0., 0., 0., &Default::default()), 2.);
        let gradient = parse_json(
            r#"{"type":"minecraft:gradient","axis":"y","from_coordinate":0,"to_coordinate":10,"from_value":-1,"to_value":1}"#,
        )
        .unwrap();
        assert_eq!(gradient.evaluate(0., 5., 0., &Default::default()), 0.);
        assert!(parse_json(
            r#"{"type":"minecraft:gradient","axis":"x","from_coordinate":0,"to_coordinate":10,"from_value":0,"to_value":1}"#
        )
        .is_err());
    }

    #[test]
    fn parses_staged_26_3_gradient_documents() {
        let assets: serde_json::Value =
            serde_json::from_str(include_str!("../data/vanilla_worldgen_26_3.json")).unwrap();
        for path in [
            "density_function/y.json",
            "density_function/overworld/caves/entrances.json",
        ] {
            let document = assets.get(path).unwrap().to_string();
            parse_json(&document).unwrap_or_else(|error| panic!("{path}: {error}"));
        }
    }

    #[test]
    fn parses_all_staged_26_3_density_documents() {
        for (path, value) in crate::assets::bundled_26_3() {
            if !path.starts_with("density_function/") {
                continue;
            }
            parse_json_26_3(&value.to_string()).unwrap_or_else(|error| panic!("{path}: {error}"));
        }
        for profile in [
            "overworld",
            "large_biomes",
            "amplified",
            "caves",
            "floating_islands",
            "nether",
            "end",
        ] {
            for field in [
                "temperature",
                "vegetation",
                "continents",
                "erosion",
                "depth",
                "ridges",
                "final_density",
                "chunk_surface_level",
            ] {
                parse_router_26_3(profile, field)
                    .unwrap_or_else(|error| panic!("{profile}/{field}: {error}"));
            }
        }
    }

    #[test]
    fn staged_26_3_router_matches_native_reference() {
        let seed = 846692123413862008;
        let ctx = EvalContext {
            seed,
            ..Default::default()
        };
        let points = [
            (0, 0, 0),
            (16, 64, 16),
            (17, -40, -9),
            (-123, 96, 45),
            (321, 200, -456),
            (-77, 250, 98),
            (1000, -64, -1000),
            (8, 120, -8),
        ];
        let expected: [(&str, [f32; 8]); 8] = [
            (
                "temperature",
                [
                    0.49582097, 0.48870158, 0.4955182, 0.50097096, 0.5724267, 0.4869105,
                    0.32993102, 0.4978149,
                ],
            ),
            (
                "vegetation",
                [
                    0.04557613,
                    0.06890445,
                    0.019507546,
                    0.1444859,
                    0.07682918,
                    0.14690222,
                    0.029576398,
                    0.024682252,
                ],
            ),
            (
                "continents",
                [
                    0.75581646,
                    0.7492041,
                    0.69042766,
                    0.8811789,
                    0.54843646,
                    0.8365062,
                    -0.17023224,
                    0.7270235,
                ],
            ),
            (
                "erosion",
                [
                    -0.34277642,
                    -0.32006657,
                    -0.3254726,
                    -0.37583047,
                    -0.22832368,
                    -0.33549446,
                    0.5820789,
                    -0.3430548,
                ],
            ),
            (
                "depth",
                [
                    0.9580052,
                    0.43988928,
                    1.2518988,
                    0.3019104,
                    -0.88131356,
                    -0.9793123,
                    0.92171866,
                    0.01328963,
                ],
            ),
            (
                "ridges",
                [
                    -0.37081897,
                    -0.3214685,
                    -0.45059785,
                    -0.40023774,
                    0.16298884,
                    -0.35310268,
                    0.25408727,
                    -0.42737743,
                ],
            ),
            (
                "chunk_surface_level",
                [112.0, 112.0, 112.0, 125.5, 75.0, 112.0, 40.0, 112.0],
            ),
            (
                "final_density",
                [
                    0.09818458,
                    0.05249249,
                    0.0921569,
                    0.018443374,
                    -0.45833334,
                    -0.45833334,
                    0.037482418,
                    0.13679834,
                ],
            ),
        ];
        let mut failures = Vec::new();
        for (field, expected_values) in expected {
            let function = parse_router_26_3("overworld", field).unwrap();
            clear_density_caches();
            for (index, ((x, y, z), expected)) in
                points.into_iter().zip(expected_values).enumerate()
            {
                let actual = evaluate_26_3(&function, x as f64, y as f64, z as f64, &ctx);
                let diff = (actual - expected as f64).abs();
                if diff > 1e-4 {
                    failures.push(format!(
                        "{field}[{index}] ({x},{y},{z}): actual {actual}, expected {expected}"
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn staged_26_3_final_density_low_y_probe_matches_native() {
        let seed = 846692123413862008;
        let ctx = EvalContext {
            seed,
            ..Default::default()
        };
        let expected = [
            (-8, -51, 0, 0.017683275_f32),
            (8, -51, 0, 0.031263843_f32),
            (-8, -51, 1, 0.01925565_f32),
            (8, -51, 8, -0.021925151_f32),
            (-8, -44, 0, -0.025188468_f32),
        ];
        let function = parse_router_26_3("overworld", "final_density").unwrap();
        let mut failures = Vec::new();
        for (x, y, z, expected) in expected {
            clear_density_caches();
            let actual = evaluate_26_3(&function, x as f64, y as f64, z as f64, &ctx);
            if (actual - expected as f64).abs() > 1e-4 {
                failures.push(format!(
                    "({x},{y},{z}): actual {actual}, expected {expected}"
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn interpolated_is_trilinear_over_cell_corners() {
        let inner = DensityFunction::YGradient {
            from: 0,
            to: 100,
            from_value: 0.,
            to_value: 100.,
        };
        let f = DensityFunction::Interpolated(Box::new(inner));
        let ctx = EvalContext::default();
        // Default cells are 4x4x8; a linear function remains unchanged.
        assert_eq!(f.evaluate(1., 4., 3., &ctx), 4.);
        // floor() is important for negative coordinates, matching Java's floorDiv.
        assert_eq!(f.evaluate(-1., 4., -1., &ctx), 4.);
    }
}
