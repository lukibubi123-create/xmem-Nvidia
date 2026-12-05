//! What the title asks of the console's ray-tracing structure builder
//! (`XboxBvhBuilder.dll`), counted (`VICTORY_HOST_RT=report`, off by
//! default): the first step towards host ray-tracing structures, which
//! changes nothing. Every call still goes to the DLL; the four imports the
//! title calls it by are bound to wrappers (`victory_hle::modules::bvh`) that
//! hand what the call names to this module first.
//!
//! Counted, and logged every 10 s:
//! - the calls by kind (prebuild of a top or a bottom level, build,
//!   rehydrate, copy by mode) and the structures they name (updates, top
//!   levels and their instances);
//! - the bottom levels' geometries: how many, their triangles, their index
//!   and vertex formats, procedural ones, ones with a transform;
//! - the sizes: the DLL's answer to each prebuild against the host device's
//!   answer for the same inputs, as the host would build them (the packed
//!   16-bit indices, format 53, as 16-bit indices; the quantised positions,
//!   format 16, as three floats; after larp's `describe`, GPL-3, the same
//!   executable); and the same for every structure built or rehydrated, by
//!   its destination (a later one at the same address takes its place, so
//!   the sums are of what stands at those addresses; an update of one that
//!   stands is counted, not sized or read again);
//! - where the structures lie: the title memory views (`crate::um`) the
//!   builds' and copies' destinations lie in (the title's structure memory),
//!   with the span the builds take in them, and those of the rehydrates'
//!   (streamed memory);
//! - the programs that test rays against structure nodes, by hash, the
//!   first time a list binds them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS,
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0, D3D12_ELEMENTS_LAYOUT_ARRAY,
    D3D12_FEATURE_D3D12_OPTIONS5, D3D12_FEATURE_DATA_D3D12_OPTIONS5,
    D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL, D3D12_RAYTRACING_GEOMETRY_DESC,
    D3D12_RAYTRACING_GEOMETRY_DESC_0, D3D12_RAYTRACING_GEOMETRY_FLAGS,
    D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC, D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
    ID3D12Device5,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_UNKNOWN,
};
use windows::core::Interface;

/// `VICTORY_HOST_RT`: `report` counts; unset, empty or `0` off.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse(std::env::var("VICTORY_HOST_RT").ok().as_deref());
        if on {
            tracing::info!("host ray tracing: the builder's calls counted, all still the DLL's (VICTORY_HOST_RT=report)");
        }
        on
    })
}

fn parse(spec: Option<&str>) -> bool {
    match spec.map(str::trim) {
        None | Some("") | Some("0") => false,
        Some("report") => true,
        Some(other) => {
            tracing::warn!(
                spec = other,
                "host ray tracing: VICTORY_HOST_RT is not report or 0 (only counting so far); off"
            );
            false
        }
    }
}

/// The 24-byte D3D12 inputs of a structure (type, flags, count, layout,
/// pointer): a top level, its build flags (the title's bits above D3D12's
/// dropped), its count, and the title address of its descriptions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    top: bool,
    flags: u32,
    count: u32,
    descs: u64,
}

/// Why a structure would not be built by the host from its description.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Refusal {
    Unreadable,
    Layout,
    Procedural,
    IndexFormat,
    VertexFormat,
    Alignment,
}

/// Title memory the title gave the builder: read as it is, `None` at 0.
fn read<T: Copy>(at: u64) -> Option<T> {
    // SAFETY: an address the title passed to the builder, of descriptions it
    // has just written for the call (as the DLL reads them).
    (at != 0).then(|| unsafe { (at as *const T).read_unaligned() })
}

fn header(at: u64) -> Result<Header, Refusal> {
    let (Some(kind), Some(flags), Some(count), Some(layout), Some(descs)) = (
        read::<u32>(at),
        read::<u32>(at + 4),
        read::<u32>(at + 8),
        read::<u32>(at + 12),
        read::<u64>(at + 16),
    ) else {
        return Err(Refusal::Unreadable);
    };
    if count > 0 && layout != 0 {
        return Err(Refusal::Layout);
    }
    Ok(Header {
        top: kind == 0,
        flags: flags & 0x3F,
        count,
        descs,
    })
}

/// The bytes of one component of a vertex format the host builds from.
fn component(format: u32) -> Option<u64> {
    match format {
        6 | 16 | 24 => Some(4),
        10 | 34 | 13 | 37 | 11 | 35 => Some(2),
        28 | 31 | 49 | 51 => Some(1),
        _ => None,
    }
}

/// One geometry of a bottom level (56 bytes: type, flags, transform, index
/// format, vertex format, index count, vertex count, index buffer, vertex
/// buffer, stride), as the title gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Geometry {
    flags: u32,
    transform: bool,
    index_format: u32,
    vertex_format: u32,
    indices: u32,
    vertices: u32,
    stride: u64,
}

fn geometry(g: u64) -> Result<Geometry, Refusal> {
    let r = |at: u64| read::<u32>(at).ok_or(Refusal::Unreadable);
    let r64 = |at: u64| read::<u64>(at).ok_or(Refusal::Unreadable);
    if r(g)? != 0 {
        return Err(Refusal::Procedural);
    }
    Ok(Geometry {
        flags: r(g + 4)?,
        transform: r64(g + 8)? != 0,
        index_format: r(g + 16)?,
        vertex_format: r(g + 20)?,
        indices: r(g + 24)?,
        vertices: r(g + 28)?,
        // The console's stride is the low 15 bits (bit 15 swaps corners of a
        // packed index buffer's triangles).
        stride: r64(g + 48)? & 0x7FFF,
    })
}

/// The geometry as the host would build it; no buffer is named (a prebuild
/// looks only at whether an address is null: `present` stands in).
fn host_geometry(g: &Geometry, present: u64) -> Result<D3D12_RAYTRACING_GEOMETRY_DESC, Refusal> {
    let comp = component(g.vertex_format).ok_or(Refusal::VertexFormat)?;
    if g.vertices > 0 && g.stride % comp != 0 {
        return Err(Refusal::Alignment);
    }
    let (vertex, stride) = if g.vertex_format == 16 {
        (DXGI_FORMAT_R32G32B32_FLOAT, 12)
    } else {
        (DXGI_FORMAT(g.vertex_format as i32), g.stride)
    };
    let (index, count) = match g.index_format {
        0 => (DXGI_FORMAT_UNKNOWN, g.indices),
        57 | 42 => (DXGI_FORMAT(g.index_format as i32), g.indices),
        53 => (DXGI_FORMAT_R16_UINT, g.indices / 3 * 3),
        _ => return Err(Refusal::IndexFormat),
    };
    let named = |yes: bool| if yes { present } else { 0 };
    Ok(D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAGS(g.flags as i32 & 3),
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: named(g.transform),
                IndexFormat: index,
                VertexFormat: vertex,
                IndexCount: count,
                VertexCount: g.vertices,
                IndexBuffer: named(g.index_format != 0),
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                    StartAddress: named(g.vertices > 0),
                    StrideInBytes: stride,
                },
            },
        },
    })
}

fn triangles(g: &Geometry) -> u64 {
    u64::from(if g.index_format == 0 {
        g.vertices
    } else {
        g.indices
    }) / 3
}

/// Geometries of one bottom level read at most.
const MOST_GEOMETRIES: u32 = 1 << 16;

/// The host device's sizes (result, scratch, update scratch) of the inputs
/// at `inputs`, as it would build them; `Err` for what it would not build
/// from the description, `Ok(None)` without host ray tracing.
fn host_sizes(inputs: u64, seen: Option<&mut Stats>) -> Result<Option<[u64; 3]>, Refusal> {
    let h = header(inputs)?;
    let mut geometries = Vec::new();
    let mut read_ones = Vec::new();
    if !h.top {
        for i in 0..u64::from(h.count.min(MOST_GEOMETRIES)) {
            let g = geometry(h.descs + i * 56)?;
            read_ones.push(g);
        }
        for g in &read_ones {
            geometries.push(host_geometry(g, PRESENT)?);
        }
    }
    if let Some(s) = seen {
        s.geometries(&read_ones);
    }
    let Some(device) = device() else {
        return Ok(None);
    };
    let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: if h.top {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL
        },
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(h.flags as i32),
        NumDescs: if h.top {
            h.count
        } else {
            geometries.len() as u32
        },
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if h.top {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                InstanceDescs: if h.count > 0 { PRESENT } else { 0 },
            }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                pGeometryDescs: geometries.as_ptr(),
            }
        },
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: inputs whose descriptions live through the call; the prebuild
    // reads no address, it only tells a null one from another.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&desc, &mut info) };
    Ok(Some([
        info.ResultDataMaxSizeInBytes,
        info.ScratchDataSizeInBytes,
        info.UpdateScratchDataSizeInBytes,
    ]))
}

/// What stands for an address in a prebuild: not null, never read.
const PRESENT: u64 = 0x1_0000;

/// The host device as `ID3D12Device5`, when it builds ray-tracing
/// structures (tier 1.0 or above; said once).
fn device() -> Option<ID3D12Device5> {
    static TIER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let device = crate::host::host()?.device.cast::<ID3D12Device5>().ok()?;
    let ready = *TIER.get_or_init(|| {
        let mut o5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
        // SAFETY: the feature's own structure and size.
        let ok = unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS5,
                (&raw mut o5).cast(),
                size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS5>() as u32,
            )
        }
        .is_ok();
        let tier = o5.RaytracingTier.0;
        tracing::info!(
            ok,
            tier,
            "host ray tracing: the host device's ray-tracing tier (10: 1.0, 11: 1.1)"
        );
        ok && tier >= 10
    });
    ready.then_some(device)
}

/// One structure the title built or rehydrated, by its destination.
#[derive(Clone, Copy, Default)]
struct Standing {
    top: bool,
    rehydrated: bool,
    console: u64,
    host: u64,
}

#[derive(Default)]
struct Stats {
    prebuild_top: u64,
    prebuild_bottom: u64,
    prebuild_stream: u64,
    /// The prebuilds' result sizes summed: the DLL's, the host's (where it
    /// would build), the DLL's of those the host would not build.
    prebuilt_console: u64,
    prebuilt_host: u64,
    prebuilt_refused_console: u64,
    build_calls: u64,
    rehydrate_calls: u64,
    builds_top: u64,
    builds_bottom: u64,
    updates: u64,
    rehydrates: u64,
    instances: u64,
    copies: BTreeMap<u32, u64>,
    refused: BTreeMap<Refusal, u64>,
    geometries: u64,
    triangles: u64,
    transforms: u64,
    index_formats: BTreeMap<u32, u64>,
    vertex_formats: BTreeMap<u32, u64>,
    standing: HashMap<u64, Standing>,
    /// Title memory views the destinations lie in: (base -> (bytes, on
    /// the card)), of builds and copies, and of rehydrates.
    arena: BTreeMap<usize, (usize, bool)>,
    streamed: BTreeMap<usize, (usize, bool)>,
    outside: u64,
    /// The lowest and the highest end of the builds' destinations (with
    /// the DLL's sizes): how much of their view the structures span.
    arena_low: u64,
    arena_high: u64,
    walkers: BTreeSet<String>,
    walkers_said: usize,
}

impl Stats {
    fn geometries(&mut self, gs: &[Geometry]) {
        for g in gs {
            self.geometries += 1;
            self.triangles += triangles(g);
            self.transforms += u64::from(g.transform);
            *self.index_formats.entry(g.index_format).or_default() += 1;
            *self.vertex_formats.entry(g.vertex_format).or_default() += 1;
        }
    }

    fn refused(&mut self, r: Refusal) {
        *self.refused.entry(r).or_default() += 1;
    }

    fn lies_in(&mut self, dest: u64, rehydrated: bool) {
        match crate::um::view_at(dest as usize) {
            Some((base, len, card)) => {
                let set = if rehydrated {
                    &mut self.streamed
                } else {
                    &mut self.arena
                };
                set.insert(base, (len, card));
            }
            None => self.outside += 1,
        }
    }
}

static STATS: Mutex<Option<Stats>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Stats) -> R) -> R {
    let mut s = STATS.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(s.get_or_insert_with(|| Stats {
        arena_low: u64::MAX,
        ..Default::default()
    }));
    drop(s);
    report();
    r
}

/// The title asked the DLL for the sizes of the inputs at `inputs`, and the
/// DLL answered `console` (result, scratch, update scratch).
pub fn prebuilt(inputs: u64, stream: u64, console: [u64; 3]) {
    if !on() {
        return;
    }
    let host = host_sizes(inputs, None);
    let top = header(inputs).is_ok_and(|h| h.top);
    with(|s| {
        if top {
            s.prebuild_top += 1;
        } else {
            s.prebuild_bottom += 1;
        }
        s.prebuild_stream += u64::from(stream != 0);
        match host {
            Ok(Some(h)) => {
                s.prebuilt_console += console[0];
                s.prebuilt_host += h[0];
            }
            Ok(None) => s.prebuilt_console += console[0],
            Err(r) => {
                s.refused(r);
                s.prebuilt_refused_console += console[0];
            }
        }
    });
}

/// One structure a build or rehydrate names: its destination, its inputs,
/// and what the DLL's prebuild says of them.
fn standing(
    s: &mut Stats,
    dest: u64,
    inputs: u64,
    rehydrated: bool,
    console: &dyn Fn(u64) -> [u64; 3],
) {
    let Ok(h) = header(inputs) else {
        s.refused(Refusal::Unreadable);
        return;
    };
    if h.top {
        s.builds_top += 1;
        s.instances += u64::from(h.count);
    } else if rehydrated {
        s.rehydrates += 1;
    } else {
        s.builds_bottom += 1;
    }
    if h.flags & 0x20 != 0 && !rehydrated {
        s.updates += 1;
        // An update of a structure that stands there: its sizes and
        // geometries are those of the build before (not read again).
        if s.standing.get(&dest).is_some_and(|x| x.top == h.top) {
            return;
        }
    }
    let host = match host_sizes(inputs, Some(s)) {
        Ok(h) => h.map_or(0, |h| h[0]),
        Err(r) => {
            s.refused(r);
            0
        }
    };
    let console = console(inputs)[0];
    s.standing.insert(
        dest,
        Standing {
            top: h.top,
            rehydrated,
            console,
            host,
        },
    );
    s.lies_in(dest, rehydrated);
    if !rehydrated {
        s.arena_low = s.arena_low.min(dest);
        s.arena_high = s.arena_high.max(dest + console);
    }
}

/// A build call: `count` descriptions of 80 bytes at `descs` (destination,
/// then the inputs); `console` is the DLL's prebuild of inputs.
pub fn built(count: u32, descs: u64, console: &dyn Fn(u64) -> [u64; 3]) {
    if !on() || descs == 0 {
        return;
    }
    with(|s| {
        s.build_calls += 1;
        for i in 0..u64::from(count.min(4096)) {
            let d = descs + i * 80;
            if let Some(dest) = read::<u64>(d).filter(|&a| a != 0) {
                standing(s, dest, d + 8, false, console);
            }
        }
    });
}

/// A rehydrate call: `count` descriptions of 48 bytes at `descs`
/// (destination, then the inputs).
pub fn rehydrated(count: u32, descs: u64, console: &dyn Fn(u64) -> [u64; 3]) {
    if !on() || descs == 0 {
        return;
    }
    with(|s| {
        s.rehydrate_calls += 1;
        for i in 0..u64::from(count.min(4096)) {
            let d = descs + i * 48;
            if let Some(dest) = read::<u64>(d).filter(|&a| a != 0) {
                standing(s, dest, d + 8, true, console);
            }
        }
    });
}

/// A copy of the structure at `source` to `dest` (`mode`: D3D12's, 0 clone,
/// 1 compact, ...).
pub fn copied(dest: u64, source: u64, mode: u32) {
    if !on() {
        return;
    }
    with(|s| {
        *s.copies.entry(mode).or_default() += 1;
        if let Some(from) = s.standing.get(&source).copied() {
            s.standing.insert(
                dest,
                Standing {
                    rehydrated: false,
                    ..from
                },
            );
        }
        s.lies_in(dest, false);
    });
}

/// A program a list binds for the first time: counted when it tests rays
/// against structure nodes.
pub(crate) fn bound(hash: &str, container: &[u8]) {
    if !on() || !walks(container) {
        return;
    }
    with(|s| {
        s.walkers.insert(hash.to_owned());
    });
}

/// Whether the program in `container` holds a ray-structure node test.
fn walks(container: &[u8]) -> bool {
    let Ok(c) = victory_shader::Container::parse(container) else {
        return false;
    };
    let Some(part) = c
        .part(victory_shader::FourCC::DXIL)
        .or(c.part(victory_shader::FourCC::ACCC))
    else {
        return false;
    };
    victory_shader::native_programs(part.data).is_ok_and(|programs| {
        programs.iter().any(|p| {
            victory_shader::gfx10::decode(&p.code).is_ok_and(|code| {
                code.iter()
                    .any(|i| i.name().is_some_and(|n| n.starts_with("image_bvh")))
            })
        })
    })
}

fn mb(b: u64) -> u64 {
    b >> 20
}

fn formats(m: &BTreeMap<u32, u64>) -> String {
    m.iter()
        .map(|(f, n)| format!("{f}:{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every 10 s, the counts since the start.
fn report() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let next = NEXT.load(Relaxed);
    if now < next
        || NEXT
            .compare_exchange(next, now + 10_000, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    let mut guard = STATS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return;
    };
    tracing::info!(
        prebuild_top = s.prebuild_top,
        prebuild_bottom = s.prebuild_bottom,
        prebuild_stream = s.prebuild_stream,
        build_calls = s.build_calls,
        builds_top = s.builds_top,
        builds_bottom = s.builds_bottom,
        updates = s.updates,
        instances = s.instances,
        rehydrate_calls = s.rehydrate_calls,
        rehydrates = s.rehydrates,
        copies_by_mode = %formats(&s.copies),
        "host ray tracing: the builder's calls since the start (VICTORY_HOST_RT=report)"
    );
    let refused = s
        .refused
        .iter()
        .map(|(r, n)| format!("{r:?}:{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    tracing::info!(
        geometries = s.geometries,
        triangles = s.triangles,
        with_transform = s.transforms,
        index_formats = %formats(&s.index_formats),
        vertex_formats = %formats(&s.vertex_formats),
        refused = %refused,
        "host ray tracing: the geometries of the bottom levels built and rehydrated since the start (formats as format:count)"
    );
    let sum = |f: &dyn Fn(&Standing) -> bool, host: bool| -> u64 {
        s.standing
            .values()
            .filter(|x| f(x))
            .map(|x| if host { x.host } else { x.console })
            .sum()
    };
    let tops = |x: &Standing| x.top;
    let built = |x: &Standing| !x.top && !x.rehydrated;
    let rehydrated = |x: &Standing| x.rehydrated;
    let views = |m: &BTreeMap<usize, (usize, bool)>| {
        let all: usize = m.values().map(|v| v.0).sum();
        let card: usize = m.values().filter(|v| v.1).map(|v| v.0).sum();
        (m.len(), mb(all as u64), mb(card as u64))
    };
    let (arena_views, arena_mb, arena_card_mb) = views(&s.arena);
    let (streamed_views, streamed_mb, streamed_card_mb) = views(&s.streamed);
    tracing::info!(
        structures = s.standing.len(),
        top_console_mb = mb(sum(&tops, false)),
        top_host_mb = mb(sum(&tops, true)),
        built_console_mb = mb(sum(&built, false)),
        built_host_mb = mb(sum(&built, true)),
        rehydrated_console_mb = mb(sum(&rehydrated, false)),
        rehydrated_host_mb = mb(sum(&rehydrated, true)),
        prebuilt_console_mb = mb(s.prebuilt_console),
        prebuilt_host_mb = mb(s.prebuilt_host),
        prebuilt_refused_console_mb = mb(s.prebuilt_refused_console),
        arena_views,
        arena_mb,
        arena_card_mb,
        streamed_views,
        streamed_mb,
        streamed_card_mb,
        outside_views = s.outside,
        arena_span_mb = mb(s.arena_high.saturating_sub(s.arena_low)),
        "host ray tracing: sizes, the DLL's against the host's (structures standing by destination; prebuilds summed over every call) and the title memory views the structures lie in"
    );
    if s.walkers.len() != s.walkers_said {
        s.walkers_said = s.walkers.len();
        let hashes = s.walkers.iter().cloned().collect::<Vec<_>>().join(" ");
        tracing::info!(n = s.walkers.len(), %hashes, "host ray tracing: programs bound that test rays against structure nodes");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_is_the_only_mode() {
        assert!(!parse(None));
        assert!(!parse(Some("0")));
        assert!(parse(Some(" report ")));
        assert!(!parse(Some("1")));
    }

    #[test]
    fn inputs_and_geometries_read_as_the_title_writes_them() {
        let mut inputs = [0u8; 24];
        inputs[0..4].copy_from_slice(&1u32.to_le_bytes());
        inputs[4..8].copy_from_slice(&0x1C2u32.to_le_bytes());
        inputs[8..12].copy_from_slice(&2u32.to_le_bytes());
        let mut g = [0u8; 56];
        g[4..8].copy_from_slice(&1u32.to_le_bytes());
        g[8..16].copy_from_slice(&0x1234u64.to_le_bytes());
        g[16..20].copy_from_slice(&53u32.to_le_bytes());
        g[20..24].copy_from_slice(&16u32.to_le_bytes());
        g[24..28].copy_from_slice(&301u32.to_le_bytes());
        g[28..32].copy_from_slice(&90u32.to_le_bytes());
        g[48..56].copy_from_slice(&(0x8000u64 | 8).to_le_bytes());
        inputs[16..24].copy_from_slice(&(g.as_ptr() as u64).to_le_bytes());
        let h = header(inputs.as_ptr() as u64).unwrap();
        assert_eq!(
            h,
            Header {
                top: false,
                flags: 2,
                count: 2,
                descs: g.as_ptr() as u64
            }
        );
        let geometry = geometry(g.as_ptr() as u64).unwrap();
        assert_eq!(
            geometry,
            Geometry {
                flags: 1,
                transform: true,
                index_format: 53,
                vertex_format: 16,
                indices: 301,
                vertices: 90,
                stride: 8
            }
        );
        assert_eq!(triangles(&geometry), 100);
        let host = host_geometry(&geometry, PRESENT).unwrap();
        // SAFETY: a triangles description, made above.
        let t = unsafe { host.Anonymous.Triangles };
        assert_eq!((t.IndexFormat, t.IndexCount), (DXGI_FORMAT_R16_UINT, 300));
        assert_eq!(
            (t.VertexFormat, t.VertexBuffer.StrideInBytes),
            (DXGI_FORMAT_R32G32B32_FLOAT, 12)
        );
        assert_eq!(t.Transform3x4, PRESENT);
    }

    #[test]
    fn what_the_host_would_not_build_is_said_why() {
        let mut g = [0u8; 56];
        g[0..4].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(geometry(g.as_ptr() as u64), Err(Refusal::Procedural));
        let odd = Geometry {
            flags: 0,
            transform: false,
            index_format: 0,
            vertex_format: 6,
            indices: 0,
            vertices: 3,
            stride: 10,
        };
        assert_eq!(host_geometry(&odd, PRESENT).err(), Some(Refusal::Alignment));
        let unknown = Geometry {
            index_format: 99,
            stride: 12,
            ..odd
        };
        assert_eq!(
            host_geometry(&unknown, PRESENT).err(),
            Some(Refusal::IndexFormat)
        );
        let mut layout = [0u8; 24];
        layout[8..12].copy_from_slice(&1u32.to_le_bytes());
        layout[12..16].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(header(layout.as_ptr() as u64), Err(Refusal::Layout));
    }
}
