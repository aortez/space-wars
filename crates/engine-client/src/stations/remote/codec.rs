//! Compact retained-geometry wire codec for remote-seats frame streaming.
//!
//! Uses `#879`'s validated `retained_compact_zstd1` layout:
//! - Camera-relative `i16` coordinates at `1 / 4096 * camera.height` with `f32` fallback
//! - `[u8; 4]` RGBA8 colors and `u16` widths/sizes at `1 / 64 px`
//! - 1-byte primitive tag with previous-fill and previous-stroke reuse
//! - Retained `PolygonGeometry` definitions compressed individually for one-time
//!   reliable TCP delivery, referenced by `u32` ID + rigid transform inside UDP frames
//! - Reusable `zstd` level-1 compressor/decompressor contexts

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Weak};

use engine_common::{
    Camera2, Fill, PolygonGeometry, PolygonGeometryHint, RenderCircle, RenderColor, RenderFrame,
    RenderLayer, RenderLine, RenderPoint, RenderPolygon, RenderPrimitive, RenderText, Stroke,
    TextAnchor,
};

const COORD_SCALE: f32 = 4096.0;
const LOCAL_SCALE: f32 = 256.0;
const ZSTD_LEVEL: i32 = 1;

/// Host retained geometry LRU limit (sized above the Seed 2 2p churn burst).
pub const HOST_RETAINED_ENTRIES: usize = 512;
/// Guest retained geometry LRU limit with headroom above host eviction so
/// inserting new defs never evicts a chunk referenced by an in-flight frame.
pub const GUEST_RETAINED_ENTRIES: usize = HOST_RETAINED_ENTRIES + 128;

// Hard bounds against malformed or adversarial packets.
const MAX_DECOMPRESSED_BYTES: usize = 2 * 1024 * 1024;
const MAX_FRAMES: usize = 8;
const MAX_LAYERS: usize = 64;
const MAX_PRIMITIVES_PER_LAYER: usize = 32_768;
const MAX_REFS_PER_FRAME: usize = 1_024;
const MAX_POLYGONS_PER_DEF: usize = 8_192;
const MAX_POINTS_PER_POLYGON: usize = 16_384;
const MAX_TEXT_BYTES: usize = 1_024;

#[derive(Clone, Copy)]
struct WireGeometryRef {
    layer: u16,
    insert_at: u32,
    id: u32,
    pos_x: f32,
    pos_y: f32,
    angle: f32,
}

struct StrippedFrame<'a> {
    camera: Camera2,
    layers: Vec<(i32, Vec<&'a RenderPrimitive>)>,
    refs: Vec<WireGeometryRef>,
}

struct HostEntry {
    id: u32,
    weak: Weak<PolygonGeometry>,
    compressed_def: Arc<[u8]>,
}

/// Host-side retained geometry cache keyed by `Arc<PolygonGeometry>` pointer.
/// Stores pre-compressed `DefineGeometry` payloads so late joiners and multiple
/// guests reuse the same compressed bytes without re-encoding.
pub struct HostGeometryCache {
    next_id: u32,
    by_ptr: HashMap<usize, HostEntry>,
    by_id: HashMap<u32, (usize, Arc<[u8]>)>,
    lru: VecDeque<usize>,
    scratch: Vec<u8>,
}

impl Default for HostGeometryCache {
    fn default() -> Self {
        Self::new()
    }
}

impl HostGeometryCache {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            by_ptr: HashMap::new(),
            by_id: HashMap::new(),
            lru: VecDeque::new(),
            scratch: Vec::with_capacity(16 * 1024),
        }
    }

    fn touch(&mut self, key: usize) {
        if let Some(pos) = self.lru.iter().position(|&k| k == key) {
            self.lru.remove(pos);
        }
        self.lru.push_back(key);
    }

    fn intern(
        &mut self,
        geom: &Arc<PolygonGeometry>,
        compressor: &mut zstd::bulk::Compressor<'static>,
    ) -> Result<(u32, Arc<[u8]>), String> {
        let key = Arc::as_ptr(geom) as usize;
        if let Some(entry) = self.by_ptr.get(&key) {
            if entry.weak.upgrade().is_some() {
                let id = entry.id;
                let payload = Arc::clone(&entry.compressed_def);
                self.touch(key);
                return Ok((id, payload));
            }
            let stale_id = entry.id;
            self.by_ptr.remove(&key);
            self.by_id.remove(&stale_id);
            if let Some(pos) = self.lru.iter().position(|&k| k == key) {
                self.lru.remove(pos);
            }
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.scratch.clear();
        encode_compact_def(&mut self.scratch, id, geom);
        let compressed: Arc<[u8]> = compressor
            .compress(&self.scratch)
            .map_err(|e| format!("zstd compress def: {e}"))?
            .into();
        self.by_ptr.insert(
            key,
            HostEntry {
                id,
                weak: Arc::downgrade(geom),
                compressed_def: Arc::clone(&compressed),
            },
        );
        self.by_id.insert(id, (key, Arc::clone(&compressed)));
        self.lru.push_back(key);
        while self.lru.len() > HOST_RETAINED_ENTRIES {
            if let Some(evicted) = self.lru.pop_front()
                && let Some(entry) = self.by_ptr.remove(&evicted)
            {
                self.by_id.remove(&entry.id);
            }
        }
        Ok((id, compressed))
    }

    pub fn get_compressed(&self, id: u32) -> Option<Arc<[u8]>> {
        self.by_id.get(&id).map(|(_, bytes)| Arc::clone(bytes))
    }
}

/// Guest-side retained geometry cache with LRU headroom above the host cache.
pub struct GuestGeometryCache {
    by_id: HashMap<u32, Arc<PolygonGeometry>>,
    lru: VecDeque<u32>,
}

impl Default for GuestGeometryCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GuestGeometryCache {
    pub fn new() -> Self {
        Self {
            by_id: HashMap::new(),
            lru: VecDeque::new(),
        }
    }

    fn touch(&mut self, id: u32) {
        if let Some(pos) = self.lru.iter().position(|&k| k == id) {
            self.lru.remove(pos);
        }
        self.lru.push_back(id);
    }

    pub fn insert(&mut self, id: u32, geom: Arc<PolygonGeometry>) {
        self.by_id.insert(id, geom);
        self.touch(id);
        while self.lru.len() > GUEST_RETAINED_ENTRIES {
            if let Some(evicted) = self.lru.pop_front() {
                self.by_id.remove(&evicted);
            }
        }
    }

    pub fn get(&mut self, id: u32) -> Result<Arc<PolygonGeometry>, String> {
        let geom = self
            .by_id
            .get(&id)
            .cloned()
            .ok_or_else(|| format!("missing retained geometry id {id}"))?;
        self.touch(id);
        Ok(geom)
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// One pre-compressed retained polygon definition keyed by host-assigned ID.
pub type CompressedDef = (u32, Arc<[u8]>);

/// Encoded frame payload plus every retained geometry ID referenced by it.
pub struct EncodedFrame {
    pub referenced_defs: Vec<CompressedDef>,
    pub payload: Vec<u8>,
}

/// Reusable host-side frame encoder.
pub struct FrameEncoder {
    compressor: zstd::bulk::Compressor<'static>,
    scratch: Vec<u8>,
}

impl FrameEncoder {
    pub fn new() -> Result<Self, String> {
        let compressor = zstd::bulk::Compressor::new(ZSTD_LEVEL)
            .map_err(|e| format!("zstd compressor init: {e}"))?;
        Ok(Self {
            compressor,
            scratch: Vec::with_capacity(32 * 1024),
        })
    }

    pub fn encode(
        &mut self,
        frames: &[RenderFrame],
        cache: &mut HostGeometryCache,
    ) -> Result<EncodedFrame, String> {
        let materialized;
        let frames = if frames.iter().any(|f| !f.retained_groups.is_empty()) {
            materialized = frames
                .iter()
                .cloned()
                .map(|mut f| {
                    f.materialize_retained_groups();
                    f
                })
                .collect::<Vec<_>>();
            &materialized[..]
        } else {
            frames
        };
        let (referenced_defs, stripped) = strip_retained(frames, cache, &mut self.compressor)?;
        self.scratch.clear();
        encode_compact_frames(&mut self.scratch, &stripped);
        let payload = self
            .compressor
            .compress(&self.scratch)
            .map_err(|e| format!("zstd compress frame: {e}"))?;
        Ok(EncodedFrame {
            referenced_defs,
            payload,
        })
    }
}

/// Reusable guest-side frame decoder.
pub struct FrameDecoder {
    decompressor: zstd::bulk::Decompressor<'static>,
    pub cache: GuestGeometryCache,
}

impl FrameDecoder {
    pub fn new() -> Result<Self, String> {
        let decompressor =
            zstd::bulk::Decompressor::new().map_err(|e| format!("zstd decompressor init: {e}"))?;
        Ok(Self {
            decompressor,
            cache: GuestGeometryCache::new(),
        })
    }

    pub fn apply_geometry_def(
        &mut self,
        expected_id: u32,
        compressed: &[u8],
    ) -> Result<(), String> {
        let raw = self
            .decompressor
            .decompress(compressed, MAX_DECOMPRESSED_BYTES)
            .map_err(|e| format!("zstd decompress def: {e}"))?;
        let mut pos = 0usize;
        let (id, geom) = decode_compact_def(&raw, &mut pos)?;
        if id != expected_id {
            return Err(format!(
                "geometry id mismatch: expected {expected_id}, got {id}"
            ));
        }
        if pos != raw.len() {
            return Err("trailing bytes in geometry def".into());
        }
        self.cache.insert(id, geom);
        Ok(())
    }

    pub fn decode(&mut self, compressed: &[u8]) -> Result<Vec<RenderFrame>, String> {
        let raw = self
            .decompressor
            .decompress(compressed, MAX_DECOMPRESSED_BYTES)
            .map_err(|e| format!("zstd decompress frame: {e}"))?;
        decode_compact_frames(&raw, &mut self.cache)
    }
}

fn strip_retained<'a>(
    frames: &'a [RenderFrame],
    cache: &mut HostGeometryCache,
    compressor: &mut zstd::bulk::Compressor<'static>,
) -> Result<(Vec<CompressedDef>, Vec<StrippedFrame<'a>>), String> {
    let mut referenced_defs: Vec<(u32, Arc<[u8]>)> = Vec::new();
    let mut seen_in_frame = Vec::new();
    let mut out_frames = Vec::with_capacity(frames.len());
    for frame in frames {
        let mut by_layer: Vec<Vec<&PolygonGeometryHint>> = vec![Vec::new(); frame.layers.len()];
        for hint in &frame.geometry_hints {
            if let Some(slot) = by_layer.get_mut(hint.layer) {
                let end = hint.first.saturating_add(hint.geometry.len());
                if end <= frame.layers[hint.layer].primitives.len() {
                    slot.push(hint);
                }
            }
        }
        let mut refs = Vec::new();
        let mut stripped_layers = Vec::with_capacity(frame.layers.len());
        for (layer_idx, layer) in frame.layers.iter().enumerate() {
            let hints = &mut by_layer[layer_idx];
            if hints.is_empty() {
                let prims: Vec<&RenderPrimitive> = layer.primitives.iter().collect();
                stripped_layers.push((layer.z, prims));
                continue;
            }
            hints.sort_by_key(|h| h.first);
            let mut prims = Vec::with_capacity(layer.primitives.len());
            let mut cursor = 0usize;
            for hint in hints.iter() {
                if hint.first < cursor {
                    continue;
                }
                let end = hint.first + hint.geometry.len();
                for p in &layer.primitives[cursor..hint.first] {
                    prims.push(p);
                }
                let (id, bytes) = cache.intern(&hint.geometry, compressor)?;
                if !seen_in_frame.contains(&id) {
                    seen_in_frame.push(id);
                    referenced_defs.push((id, bytes));
                }
                refs.push(WireGeometryRef {
                    layer: layer_idx as u16,
                    insert_at: prims.len() as u32,
                    id,
                    pos_x: hint.position.x,
                    pos_y: hint.position.y,
                    angle: hint.angle,
                });
                cursor = end;
            }
            for p in &layer.primitives[cursor..] {
                prims.push(p);
            }
            stripped_layers.push((layer.z, prims));
        }
        out_frames.push(StrippedFrame {
            camera: frame.camera,
            layers: stripped_layers,
            refs,
        });
    }
    Ok((referenced_defs, out_frames))
}

fn expand_refs_into_frame(
    camera: Camera2,
    mut layers: Vec<RenderLayer>,
    refs: &[WireGeometryRef],
    cache: &mut GuestGeometryCache,
) -> Result<RenderFrame, String> {
    let mut hints = Vec::with_capacity(refs.len());
    let mut refs_by_layer: Vec<Vec<&WireGeometryRef>> = vec![Vec::new(); layers.len()];
    for r in refs {
        let idx = r.layer as usize;
        let slot = refs_by_layer
            .get_mut(idx)
            .ok_or_else(|| format!("ref layer index {idx} out of range"))?;
        slot.push(r);
    }

    for (layer_idx, layer_refs) in refs_by_layer.into_iter().enumerate() {
        if layer_refs.is_empty() {
            continue;
        }
        let base = std::mem::take(&mut layers[layer_idx].primitives);
        let mut resolved = Vec::with_capacity(layer_refs.len());
        let mut extra = 0usize;
        for r in &layer_refs {
            let geom = cache.get(r.id)?;
            extra = extra.saturating_add(geom.len());
            if base.len().saturating_add(extra) > MAX_PRIMITIVES_PER_LAYER {
                return Err("expanded layer exceeds primitive limit".into());
            }
            resolved.push((*r, geom));
        }
        let mut out = Vec::with_capacity(base.len() + extra);
        let mut cursor = 0usize;
        let mut base_iter = base.into_iter();
        for (r, geom) in resolved {
            let target = r.insert_at as usize;
            while cursor < target {
                if let Some(p) = base_iter.next() {
                    out.push(p);
                }
                cursor += 1;
            }
            let first = out.len();
            let (sin_a, cos_a) = r.angle.sin_cos();
            for local in geom.polygons() {
                let mut points = Vec::with_capacity(local.points.len());
                for pt in &local.points {
                    let rx = pt.x * cos_a - pt.y * sin_a + r.pos_x;
                    let ry = pt.x * sin_a + pt.y * cos_a + r.pos_y;
                    points.push(RenderPoint::new(rx, ry));
                }
                out.push(RenderPrimitive::Polygon(RenderPolygon {
                    points,
                    fill: local.fill,
                    stroke: local.stroke,
                }));
            }
            hints.push(PolygonGeometryHint {
                layer: layer_idx,
                first,
                geometry: geom,
                position: RenderPoint::new(r.pos_x, r.pos_y),
                angle: r.angle,
            });
        }
        out.extend(base_iter);
        layers[layer_idx].primitives = out;
    }

    Ok(RenderFrame {
        camera,
        layers,
        geometry_hints: hints,
        retained_groups: Vec::new(),
    })
}

// ---------- Compact Binary Primitives ----------

fn write_varint(buf: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn read_varint(slice: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        if *pos >= slice.len() {
            return Err("unexpected EOF reading varint".into());
        }
        let b = slice[*pos];
        *pos += 1;
        result |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 64 {
            return Err("varint overflow".into());
        }
    }
}

fn read_bounded_usize(
    slice: &[u8],
    pos: &mut usize,
    max: usize,
    what: &str,
) -> Result<usize, String> {
    let raw = read_varint(slice, pos)?;
    let value = usize::try_from(raw).map_err(|_| format!("{what} length overflow"))?;
    if value > max {
        return Err(format!("{what} count {value} exceeds limit {max}"));
    }
    Ok(value)
}

fn write_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn read_f32(slice: &[u8], pos: &mut usize) -> Result<f32, String> {
    if *pos + 4 > slice.len() {
        return Err("unexpected EOF reading f32".into());
    }
    let bytes: [u8; 4] = slice[*pos..*pos + 4].try_into().unwrap();
    *pos += 4;
    let value = f32::from_le_bytes(bytes);
    if !value.is_finite() {
        return Err("non-finite f32 in wire frame".into());
    }
    Ok(value)
}

fn write_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn read_i32(slice: &[u8], pos: &mut usize) -> Result<i32, String> {
    if *pos + 4 > slice.len() {
        return Err("unexpected EOF reading i32".into());
    }
    let bytes: [u8; 4] = slice[*pos..*pos + 4].try_into().unwrap();
    *pos += 4;
    Ok(i32::from_le_bytes(bytes))
}

fn write_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn read_i16(slice: &[u8], pos: &mut usize) -> Result<i16, String> {
    if *pos + 2 > slice.len() {
        return Err("unexpected EOF reading i16".into());
    }
    let bytes: [u8; 2] = slice[*pos..*pos + 2].try_into().unwrap();
    *pos += 2;
    Ok(i16::from_le_bytes(bytes))
}

fn write_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn read_u16(slice: &[u8], pos: &mut usize) -> Result<u16, String> {
    if *pos + 2 > slice.len() {
        return Err("unexpected EOF reading u16".into());
    }
    let bytes: [u8; 2] = slice[*pos..*pos + 2].try_into().unwrap();
    *pos += 2;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u8(slice: &[u8], pos: &mut usize) -> Result<u8, String> {
    if *pos >= slice.len() {
        return Err("unexpected EOF reading u8".into());
    }
    let b = slice[*pos];
    *pos += 1;
    Ok(b)
}

fn pack_rgba(c: RenderColor) -> [u8; 4] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn unpack_rgba(b: [u8; 4]) -> RenderColor {
    RenderColor::rgba(
        f32::from(b[0]) / 255.0,
        f32::from(b[1]) / 255.0,
        f32::from(b[2]) / 255.0,
        f32::from(b[3]) / 255.0,
    )
}

fn read_rgba(slice: &[u8], pos: &mut usize) -> Result<[u8; 4], String> {
    if *pos + 4 > slice.len() {
        return Err("unexpected EOF reading rgba".into());
    }
    let out = [
        slice[*pos],
        slice[*pos + 1],
        slice[*pos + 2],
        slice[*pos + 3],
    ];
    *pos += 4;
    Ok(out)
}

fn pack_width(w: f32) -> u16 {
    (w.clamp(0.0, 1023.9) * 64.0).round() as u16
}

fn unpack_width(w: u16) -> f32 {
    f32::from(w) / 64.0
}

fn quantize_point(p: RenderPoint, camera: Camera2) -> Option<(i16, i16)> {
    let scale = COORD_SCALE / camera.height.max(1e-6);
    let qx = ((p.x - camera.center.x) * scale).round();
    let qy = ((p.y - camera.center.y) * scale).round();
    if qx.is_finite()
        && qy.is_finite()
        && (-32760.0..=32760.0).contains(&qx)
        && (-32760.0..=32760.0).contains(&qy)
    {
        Some((qx as i16, qy as i16))
    } else {
        None
    }
}

fn dequantize_point(qx: i16, qy: i16, camera: Camera2) -> RenderPoint {
    let inv = camera.height / COORD_SCALE;
    RenderPoint::new(
        camera.center.x + f32::from(qx) * inv,
        camera.center.y + f32::from(qy) * inv,
    )
}

fn quantize_radius(r: f32, camera: Camera2) -> Option<u16> {
    let scale = COORD_SCALE / camera.height.max(1e-6);
    let qr = (r * scale).round();
    if qr.is_finite() && (0.0..=65530.0).contains(&qr) {
        Some(qr as u16)
    } else {
        None
    }
}

fn dequantize_radius(qr: u16, camera: Camera2) -> f32 {
    f32::from(qr) * (camera.height / COORD_SCALE)
}

// ---------- Compact Retained Geometry Definition ----------

fn encode_compact_def(buf: &mut Vec<u8>, id: u32, geom: &PolygonGeometry) {
    write_varint(buf, u64::from(id));
    let polys = geom.polygons();
    write_varint(buf, polys.len() as u64);
    let origin = polys
        .first()
        .and_then(|p| p.points.first().copied())
        .unwrap_or(RenderPoint::ZERO);
    write_f32(buf, origin.x);
    write_f32(buf, origin.y);
    let mut prev_fill: Option<[u8; 4]> = None;
    let mut prev_stroke: Option<([u8; 4], u16)> = None;
    for poly in polys {
        let mut qpts = Vec::with_capacity(poly.points.len());
        let mut fits = true;
        for pt in &poly.points {
            let qx = ((pt.x - origin.x) * LOCAL_SCALE).round();
            let qy = ((pt.y - origin.y) * LOCAL_SCALE).round();
            if qx.is_finite()
                && qy.is_finite()
                && (-32760.0..=32760.0).contains(&qx)
                && (-32760.0..=32760.0).contains(&qy)
            {
                qpts.push((qx as i16, qy as i16));
            } else {
                fits = false;
                break;
            }
        }
        let fill_rgba = poly.fill.map(|f| pack_rgba(f.color));
        let stroke_packed = poly
            .stroke
            .map(|s| (pack_rgba(s.color), pack_width(s.width)));
        let reuse_fill = fill_rgba.is_some() && fill_rgba == prev_fill;
        let reuse_stroke = stroke_packed.is_some() && stroke_packed == prev_stroke;
        let mut flags = 0u8;
        if fill_rgba.is_some() {
            flags |= 1 << 0;
        }
        if stroke_packed.is_some() {
            flags |= 1 << 1;
        }
        if reuse_fill {
            flags |= 1 << 2;
        }
        if reuse_stroke {
            flags |= 1 << 3;
        }
        if !fits {
            flags |= 1 << 4;
        }
        buf.push(flags);
        if let Some(rgba) = fill_rgba
            && !reuse_fill
        {
            buf.extend_from_slice(&rgba);
            prev_fill = Some(rgba);
        }
        if let Some((rgba, w)) = stroke_packed
            && !reuse_stroke
        {
            buf.extend_from_slice(&rgba);
            write_u16(buf, w);
            prev_stroke = Some((rgba, w));
        }
        write_varint(buf, poly.points.len() as u64);
        if fits {
            for (qx, qy) in qpts {
                write_i16(buf, qx);
                write_i16(buf, qy);
            }
        } else {
            for pt in &poly.points {
                write_f32(buf, pt.x);
                write_f32(buf, pt.y);
            }
        }
    }
}

fn decode_compact_def(
    slice: &[u8],
    pos: &mut usize,
) -> Result<(u32, Arc<PolygonGeometry>), String> {
    let id = u32::try_from(read_varint(slice, pos)?).map_err(|_| "geometry id overflow")?;
    let count = read_bounded_usize(slice, pos, MAX_POLYGONS_PER_DEF, "def polygon")?;
    let ox = read_f32(slice, pos)?;
    let oy = read_f32(slice, pos)?;
    let mut prev_fill: Option<[u8; 4]> = None;
    let mut prev_stroke: Option<([u8; 4], u16)> = None;
    let mut polys = Vec::with_capacity(count);
    let inv = 1.0 / LOCAL_SCALE;
    for _ in 0..count {
        let flags = read_u8(slice, pos)?;
        let has_fill = (flags & (1 << 0)) != 0;
        let has_stroke = (flags & (1 << 1)) != 0;
        let reuse_fill = (flags & (1 << 2)) != 0;
        let reuse_stroke = (flags & (1 << 3)) != 0;
        let wide = (flags & (1 << 4)) != 0;
        let fill = if has_fill {
            let rgba = if reuse_fill {
                prev_fill.ok_or("compact def missing prev_fill")?
            } else {
                let r = read_rgba(slice, pos)?;
                prev_fill = Some(r);
                r
            };
            Some(Fill::new(unpack_rgba(rgba)))
        } else {
            None
        };
        let stroke = if has_stroke {
            let (rgba, w) = if reuse_stroke {
                prev_stroke.ok_or("compact def missing prev_stroke")?
            } else {
                let r = read_rgba(slice, pos)?;
                let w = read_u16(slice, pos)?;
                prev_stroke = Some((r, w));
                (r, w)
            };
            Some(Stroke::new(unpack_rgba(rgba), unpack_width(w)))
        } else {
            None
        };
        let npts = read_bounded_usize(slice, pos, MAX_POINTS_PER_POLYGON, "def polygon point")?;
        let mut points = Vec::with_capacity(npts);
        if !wide {
            for _ in 0..npts {
                let qx = read_i16(slice, pos)?;
                let qy = read_i16(slice, pos)?;
                points.push(RenderPoint::new(
                    ox + f32::from(qx) * inv,
                    oy + f32::from(qy) * inv,
                ));
            }
        } else {
            for _ in 0..npts {
                let x = read_f32(slice, pos)?;
                let y = read_f32(slice, pos)?;
                points.push(RenderPoint::new(x, y));
            }
        }
        polys.push(RenderPolygon {
            points,
            fill,
            stroke,
        });
    }
    let geom = PolygonGeometry::new(polys)?;
    Ok((id, Arc::new(geom)))
}

// ---------- Compact Frames + Layers ----------

fn encode_compact_frames(buf: &mut Vec<u8>, frames: &[StrippedFrame<'_>]) {
    write_varint(buf, frames.len() as u64);
    for frame in frames {
        write_f32(buf, frame.camera.center.x);
        write_f32(buf, frame.camera.center.y);
        write_f32(buf, frame.camera.height);
        write_varint(buf, frame.layers.len() as u64);
        for (z, prims) in &frame.layers {
            write_i32(buf, *z);
            encode_compact_layer(buf, frame.camera, prims);
        }
        write_varint(buf, frame.refs.len() as u64);
        for r in &frame.refs {
            write_u16(buf, r.layer);
            write_varint(buf, u64::from(r.insert_at));
            write_varint(buf, u64::from(r.id));
            write_f32(buf, r.pos_x);
            write_f32(buf, r.pos_y);
            write_f32(buf, r.angle);
        }
    }
}

fn decode_compact_frames(
    raw: &[u8],
    cache: &mut GuestGeometryCache,
) -> Result<Vec<RenderFrame>, String> {
    let mut pos = 0usize;
    let nframes = read_bounded_usize(raw, &mut pos, MAX_FRAMES, "frame")?;
    let mut out = Vec::with_capacity(nframes);
    for _ in 0..nframes {
        let cx = read_f32(raw, &mut pos)?;
        let cy = read_f32(raw, &mut pos)?;
        let ch = read_f32(raw, &mut pos)?;
        if ch <= 0.0 {
            return Err("non-positive camera height".into());
        }
        let camera = Camera2::new(RenderPoint::new(cx, cy), ch);
        let nlayers = read_bounded_usize(raw, &mut pos, MAX_LAYERS, "layer")?;
        let mut layers = Vec::with_capacity(nlayers);
        for _ in 0..nlayers {
            let z = read_i32(raw, &mut pos)?;
            let primitives = decode_compact_layer(raw, &mut pos, camera)?;
            layers.push(RenderLayer { z, primitives });
        }
        let nrefs = read_bounded_usize(raw, &mut pos, MAX_REFS_PER_FRAME, "geometry ref")?;
        let mut refs = Vec::with_capacity(nrefs);
        for _ in 0..nrefs {
            let layer = read_u16(raw, &mut pos)?;
            let insert_at =
                u32::try_from(read_varint(raw, &mut pos)?).map_err(|_| "insert_at overflow")?;
            let id = u32::try_from(read_varint(raw, &mut pos)?).map_err(|_| "ref id overflow")?;
            let pos_x = read_f32(raw, &mut pos)?;
            let pos_y = read_f32(raw, &mut pos)?;
            let angle = read_f32(raw, &mut pos)?;
            refs.push(WireGeometryRef {
                layer,
                insert_at,
                id,
                pos_x,
                pos_y,
                angle,
            });
        }
        out.push(expand_refs_into_frame(camera, layers, &refs, cache)?);
    }
    if pos != raw.len() {
        return Err("trailing bytes in compact frame".into());
    }
    Ok(out)
}

fn encode_compact_layer(buf: &mut Vec<u8>, camera: Camera2, primitives: &[&RenderPrimitive]) {
    write_varint(buf, primitives.len() as u64);
    let mut prev_fill: Option<[u8; 4]> = None;
    let mut prev_stroke: Option<([u8; 4], u16)> = None;
    for prim in primitives {
        match prim {
            RenderPrimitive::Circle(c) => {
                let qpos = quantize_point(c.center, camera);
                let qrad = quantize_radius(c.radius, camera);
                let wide = qpos.is_none() || qrad.is_none();
                let fill_rgba = c.fill.map(|f| pack_rgba(f.color));
                let stroke_packed = c.stroke.map(|s| (pack_rgba(s.color), pack_width(s.width)));
                let reuse_fill = fill_rgba.is_some() && fill_rgba == prev_fill;
                let reuse_stroke = stroke_packed.is_some() && stroke_packed == prev_stroke;
                let mut tag = 0u8;
                if fill_rgba.is_some() {
                    tag |= 1 << 2;
                }
                if stroke_packed.is_some() {
                    tag |= 1 << 3;
                }
                if reuse_fill {
                    tag |= 1 << 4;
                }
                if reuse_stroke {
                    tag |= 1 << 5;
                }
                if wide {
                    tag |= 1 << 6;
                }
                buf.push(tag);
                if let (Some((qx, qy)), Some(qr)) = (qpos, qrad) {
                    write_i16(buf, qx);
                    write_i16(buf, qy);
                    write_u16(buf, qr);
                } else {
                    write_f32(buf, c.center.x);
                    write_f32(buf, c.center.y);
                    write_f32(buf, c.radius);
                }
                if let Some(rgba) = fill_rgba
                    && !reuse_fill
                {
                    buf.extend_from_slice(&rgba);
                    prev_fill = Some(rgba);
                }
                if let Some((rgba, w)) = stroke_packed
                    && !reuse_stroke
                {
                    buf.extend_from_slice(&rgba);
                    write_u16(buf, w);
                    prev_stroke = Some((rgba, w));
                }
            }
            RenderPrimitive::Line(l) => {
                let qa = quantize_point(l.start, camera);
                let qb = quantize_point(l.end, camera);
                let wide = qa.is_none() || qb.is_none();
                let stroke_packed = (pack_rgba(l.stroke.color), pack_width(l.stroke.width));
                let reuse_stroke = Some(stroke_packed) == prev_stroke;
                let mut tag = 1u8;
                if reuse_stroke {
                    tag |= 1 << 5;
                }
                if wide {
                    tag |= 1 << 6;
                }
                buf.push(tag);
                if let (Some((ax, ay)), Some((bx, by))) = (qa, qb) {
                    write_i16(buf, ax);
                    write_i16(buf, ay);
                    write_i16(buf, bx);
                    write_i16(buf, by);
                } else {
                    write_f32(buf, l.start.x);
                    write_f32(buf, l.start.y);
                    write_f32(buf, l.end.x);
                    write_f32(buf, l.end.y);
                }
                if !reuse_stroke {
                    buf.extend_from_slice(&stroke_packed.0);
                    write_u16(buf, stroke_packed.1);
                    prev_stroke = Some(stroke_packed);
                }
            }
            RenderPrimitive::Polygon(p) => {
                let mut qpts = Vec::with_capacity(p.points.len());
                let mut fits = true;
                for pt in &p.points {
                    if let Some(q) = quantize_point(*pt, camera) {
                        qpts.push(q);
                    } else {
                        fits = false;
                        break;
                    }
                }
                let fill_rgba = p.fill.map(|f| pack_rgba(f.color));
                let stroke_packed = p.stroke.map(|s| (pack_rgba(s.color), pack_width(s.width)));
                let reuse_fill = fill_rgba.is_some() && fill_rgba == prev_fill;
                let reuse_stroke = stroke_packed.is_some() && stroke_packed == prev_stroke;
                let mut tag = 2u8;
                if fill_rgba.is_some() {
                    tag |= 1 << 2;
                }
                if stroke_packed.is_some() {
                    tag |= 1 << 3;
                }
                if reuse_fill {
                    tag |= 1 << 4;
                }
                if reuse_stroke {
                    tag |= 1 << 5;
                }
                if !fits {
                    tag |= 1 << 6;
                }
                buf.push(tag);
                if let Some(rgba) = fill_rgba
                    && !reuse_fill
                {
                    buf.extend_from_slice(&rgba);
                    prev_fill = Some(rgba);
                }
                if let Some((rgba, w)) = stroke_packed
                    && !reuse_stroke
                {
                    buf.extend_from_slice(&rgba);
                    write_u16(buf, w);
                    prev_stroke = Some((rgba, w));
                }
                write_varint(buf, p.points.len() as u64);
                if fits {
                    for (qx, qy) in qpts {
                        write_i16(buf, qx);
                        write_i16(buf, qy);
                    }
                } else {
                    for pt in &p.points {
                        write_f32(buf, pt.x);
                        write_f32(buf, pt.y);
                    }
                }
            }
            RenderPrimitive::Text(t) => {
                let qpos = quantize_point(t.position, camera);
                let wide = qpos.is_none();
                let rgba = pack_rgba(t.color);
                let reuse_fill = Some(rgba) == prev_fill;
                let mut tag = 3u8;
                if t.anchor == TextAnchor::Center {
                    tag |= 1 << 2;
                }
                if reuse_fill {
                    tag |= 1 << 4;
                }
                if wide {
                    tag |= 1 << 6;
                }
                buf.push(tag);
                if let Some((qx, qy)) = qpos {
                    write_i16(buf, qx);
                    write_i16(buf, qy);
                } else {
                    write_f32(buf, t.position.x);
                    write_f32(buf, t.position.y);
                }
                if !reuse_fill {
                    buf.extend_from_slice(&rgba);
                    prev_fill = Some(rgba);
                }
                write_u16(buf, pack_width(t.size));
                let bytes = t.text.as_bytes();
                let len = bytes.len().min(MAX_TEXT_BYTES);
                write_varint(buf, len as u64);
                buf.extend_from_slice(&bytes[..len]);
            }
        }
    }
}

fn decode_compact_layer(
    slice: &[u8],
    pos: &mut usize,
    camera: Camera2,
) -> Result<Vec<RenderPrimitive>, String> {
    let count = read_bounded_usize(slice, pos, MAX_PRIMITIVES_PER_LAYER, "layer primitive")?;
    let mut prims = Vec::with_capacity(count);
    let mut prev_fill: Option<[u8; 4]> = None;
    let mut prev_stroke: Option<([u8; 4], u16)> = None;
    for _ in 0..count {
        let tag = read_u8(slice, pos)?;
        let kind = tag & 0x3;
        let bit2 = (tag & (1 << 2)) != 0;
        let bit3 = (tag & (1 << 3)) != 0;
        let reuse_fill = (tag & (1 << 4)) != 0;
        let reuse_stroke = (tag & (1 << 5)) != 0;
        let wide = (tag & (1 << 6)) != 0;
        match kind {
            0 => {
                let (center, radius) = if !wide {
                    let qx = read_i16(slice, pos)?;
                    let qy = read_i16(slice, pos)?;
                    let qr = read_u16(slice, pos)?;
                    (
                        dequantize_point(qx, qy, camera),
                        dequantize_radius(qr, camera),
                    )
                } else {
                    let x = read_f32(slice, pos)?;
                    let y = read_f32(slice, pos)?;
                    let r = read_f32(slice, pos)?;
                    (RenderPoint::new(x, y), r)
                };
                let fill = if bit2 {
                    let rgba = if reuse_fill {
                        prev_fill.ok_or("circle missing prev_fill")?
                    } else {
                        let r = read_rgba(slice, pos)?;
                        prev_fill = Some(r);
                        r
                    };
                    Some(Fill::new(unpack_rgba(rgba)))
                } else {
                    None
                };
                let stroke = if bit3 {
                    let (rgba, w) = if reuse_stroke {
                        prev_stroke.ok_or("circle missing prev_stroke")?
                    } else {
                        let r = read_rgba(slice, pos)?;
                        let w = read_u16(slice, pos)?;
                        prev_stroke = Some((r, w));
                        (r, w)
                    };
                    Some(Stroke::new(unpack_rgba(rgba), unpack_width(w)))
                } else {
                    None
                };
                prims.push(RenderPrimitive::Circle(RenderCircle {
                    center,
                    radius,
                    fill,
                    stroke,
                }));
            }
            1 => {
                let (start, end) = if !wide {
                    let ax = read_i16(slice, pos)?;
                    let ay = read_i16(slice, pos)?;
                    let bx = read_i16(slice, pos)?;
                    let by = read_i16(slice, pos)?;
                    (
                        dequantize_point(ax, ay, camera),
                        dequantize_point(bx, by, camera),
                    )
                } else {
                    let ax = read_f32(slice, pos)?;
                    let ay = read_f32(slice, pos)?;
                    let bx = read_f32(slice, pos)?;
                    let by = read_f32(slice, pos)?;
                    (RenderPoint::new(ax, ay), RenderPoint::new(bx, by))
                };
                let (rgba, w) = if reuse_stroke {
                    prev_stroke.ok_or("line missing prev_stroke")?
                } else {
                    let r = read_rgba(slice, pos)?;
                    let w = read_u16(slice, pos)?;
                    prev_stroke = Some((r, w));
                    (r, w)
                };
                prims.push(RenderPrimitive::Line(RenderLine {
                    start,
                    end,
                    stroke: Stroke::new(unpack_rgba(rgba), unpack_width(w)),
                }));
            }
            2 => {
                let fill = if bit2 {
                    let rgba = if reuse_fill {
                        prev_fill.ok_or("polygon missing prev_fill")?
                    } else {
                        let r = read_rgba(slice, pos)?;
                        prev_fill = Some(r);
                        r
                    };
                    Some(Fill::new(unpack_rgba(rgba)))
                } else {
                    None
                };
                let stroke = if bit3 {
                    let (rgba, w) = if reuse_stroke {
                        prev_stroke.ok_or("polygon missing prev_stroke")?
                    } else {
                        let r = read_rgba(slice, pos)?;
                        let w = read_u16(slice, pos)?;
                        prev_stroke = Some((r, w));
                        (r, w)
                    };
                    Some(Stroke::new(unpack_rgba(rgba), unpack_width(w)))
                } else {
                    None
                };
                let npts = read_bounded_usize(slice, pos, MAX_POINTS_PER_POLYGON, "polygon point")?;
                let mut points = Vec::with_capacity(npts);
                if !wide {
                    for _ in 0..npts {
                        let qx = read_i16(slice, pos)?;
                        let qy = read_i16(slice, pos)?;
                        points.push(dequantize_point(qx, qy, camera));
                    }
                } else {
                    for _ in 0..npts {
                        let x = read_f32(slice, pos)?;
                        let y = read_f32(slice, pos)?;
                        points.push(RenderPoint::new(x, y));
                    }
                }
                prims.push(RenderPrimitive::Polygon(RenderPolygon {
                    points,
                    fill,
                    stroke,
                }));
            }
            3 => {
                let position = if !wide {
                    let qx = read_i16(slice, pos)?;
                    let qy = read_i16(slice, pos)?;
                    dequantize_point(qx, qy, camera)
                } else {
                    let x = read_f32(slice, pos)?;
                    let y = read_f32(slice, pos)?;
                    RenderPoint::new(x, y)
                };
                let rgba = if reuse_fill {
                    prev_fill.ok_or("text missing prev_fill")?
                } else {
                    let r = read_rgba(slice, pos)?;
                    prev_fill = Some(r);
                    r
                };
                let size = unpack_width(read_u16(slice, pos)?);
                let len = read_bounded_usize(slice, pos, MAX_TEXT_BYTES, "text")?;
                if *pos + len > slice.len() {
                    return Err("unexpected EOF reading text".into());
                }
                let text = std::str::from_utf8(&slice[*pos..*pos + len])
                    .map_err(|e| format!("invalid utf8 in text: {e}"))?
                    .to_owned();
                *pos += len;
                prims.push(RenderPrimitive::Text(RenderText {
                    position,
                    text,
                    color: unpack_rgba(rgba),
                    size,
                    anchor: if bit2 {
                        TextAnchor::Center
                    } else {
                        TextAnchor::TopLeft
                    },
                }));
            }
            _ => unreachable!(),
        }
    }
    Ok(prims)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_geometry(offset_x: f32) -> Arc<PolygonGeometry> {
        Arc::new(
            PolygonGeometry::new(vec![RenderPolygon {
                points: vec![
                    RenderPoint::new(offset_x, 0.0),
                    RenderPoint::new(offset_x + 4.0, 0.0),
                    RenderPoint::new(offset_x + 2.0, 3.0),
                ],
                fill: Some(Fill::new(RenderColor::rgb(0.4, 0.6, 0.2))),
                stroke: Some(Stroke::new(RenderColor::rgb(0.1, 0.2, 0.1), 1.5)),
            }])
            .unwrap(),
        )
    }

    #[test]
    fn roundtrip_preserves_primitives_and_retained_geometry_hints() {
        let geom = sample_geometry(10.0);
        let pos = RenderPoint::new(25.0, -12.0);
        let angle = 0.5_f32;
        let (sin_a, cos_a) = angle.sin_cos();
        let expanded = RenderPolygon {
            points: geom.polygons()[0]
                .points
                .iter()
                .map(|pt| {
                    RenderPoint::new(
                        pt.x * cos_a - pt.y * sin_a + pos.x,
                        pt.x * sin_a + pt.y * cos_a + pos.y,
                    )
                })
                .collect(),
            fill: geom.polygons()[0].fill,
            stroke: geom.polygons()[0].stroke,
        };
        let frame = RenderFrame {
            camera: Camera2::new(RenderPoint::new(20.0, -10.0), 100.0),
            layers: vec![RenderLayer {
                z: 2,
                primitives: vec![
                    RenderPrimitive::Circle(RenderCircle {
                        center: RenderPoint::new(15.0, -5.0),
                        radius: 4.5,
                        fill: Some(Fill::new(RenderColor::rgba(0.9, 0.2, 0.1, 0.8))),
                        stroke: None,
                    }),
                    RenderPrimitive::Polygon(expanded),
                    RenderPrimitive::Line(RenderLine {
                        start: RenderPoint::new(-5000.0, 4000.0), // exercises f32 wide escape
                        end: RenderPoint::new(5000.0, -4000.0),
                        stroke: Stroke::new(RenderColor::rgb(0.8, 0.8, 1.0), 2.0),
                    }),
                    RenderPrimitive::Text(RenderText {
                        position: RenderPoint::new(22.0, -8.0),
                        text: "P1 · 04:59".into(),
                        color: RenderColor::rgb(1.0, 1.0, 1.0),
                        size: 14.0,
                        anchor: TextAnchor::Center,
                    }),
                ],
            }],
            geometry_hints: vec![PolygonGeometryHint {
                layer: 0,
                first: 1,
                geometry: Arc::clone(&geom),
                position: pos,
                angle,
            }],
            retained_groups: Vec::new(),
        };

        let mut host_cache = HostGeometryCache::new();
        let mut encoder = FrameEncoder::new().unwrap();
        let mut decoder = FrameDecoder::new().unwrap();

        let encoded = encoder.encode(&[frame.clone()], &mut host_cache).unwrap();
        assert_eq!(encoded.referenced_defs.len(), 1);
        for (id, def_bytes) in &encoded.referenced_defs {
            decoder.apply_geometry_def(*id, def_bytes).unwrap();
        }
        let decoded = decoder.decode(&encoded.payload).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].layers.len(), 1);
        assert_eq!(decoded[0].layers[0].primitives.len(), 4);
        assert_eq!(decoded[0].geometry_hints.len(), 1);
        assert_eq!(decoded[0].geometry_hints[0].first, 1);
        assert_eq!(decoded[0].geometry_hints[0].geometry.len(), 1);
        if let RenderPrimitive::Text(t) = &decoded[0].layers[0].primitives[3] {
            assert_eq!(t.text, "P1 · 04:59");
            assert_eq!(t.anchor, TextAnchor::Center);
        } else {
            panic!("expected text primitive");
        }
    }

    #[test]
    fn retained_cache_handles_heavy_churn_beyond_host_cap() {
        let mut host_cache = HostGeometryCache::new();
        let mut encoder = FrameEncoder::new().unwrap();
        let mut decoder = FrameDecoder::new().unwrap();
        let mut geoms = Vec::new();
        for i in 0..(HOST_RETAINED_ENTRIES + 200) {
            let g = sample_geometry(i as f32);
            let frame = RenderFrame {
                camera: Camera2::new(RenderPoint::ZERO, 100.0),
                layers: vec![RenderLayer {
                    z: 0,
                    primitives: vec![RenderPrimitive::Polygon(g.polygons()[0].clone())],
                }],
                geometry_hints: vec![PolygonGeometryHint {
                    layer: 0,
                    first: 0,
                    geometry: Arc::clone(&g),
                    position: RenderPoint::ZERO,
                    angle: 0.0,
                }],
                retained_groups: Vec::new(),
            };
            let encoded = encoder.encode(&[frame], &mut host_cache).unwrap();
            for (id, def_bytes) in &encoded.referenced_defs {
                decoder.apply_geometry_def(*id, def_bytes).unwrap();
            }
            let decoded = decoder.decode(&encoded.payload).unwrap();
            assert_eq!(decoded[0].layers[0].primitives.len(), 1);
            geoms.push(g);
        }
        assert_eq!(decoder.cache.len(), GUEST_RETAINED_ENTRIES);
    }

    #[test]
    fn malformed_packets_are_rejected_cleanly() {
        let mut decoder = FrameDecoder::new().unwrap();
        assert!(decoder.decode(b"not zstd").is_err());
        assert!(decoder.apply_geometry_def(1, b"garbage").is_err());
        let mut comp = zstd::bulk::Compressor::new(1).unwrap();
        // Huge claimed frame count (1000 > MAX_FRAMES).
        let mut bad = Vec::new();
        write_varint(&mut bad, 1000);
        let compressed = comp.compress(&bad).unwrap();
        assert!(decoder.decode(&compressed).is_err());
    }
}
