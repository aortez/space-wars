use engine_common::{
    Camera2, Fill, PolygonGeometry, PolygonGeometryHint, RenderCircle, RenderColor, RenderFrame,
    RenderLayer, RenderLine, RenderPoint, RenderPolygon, RenderPrimitive, RenderText, Stroke,
    TextAnchor,
};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    sync::{Arc, Weak},
};

const COORD_SCALE: f32 = 4096.0;
const LOCAL_SCALE: f32 = 256.0;
const MAX_RETAINED_ENTRIES: usize = 256;
// Guest keeps headroom above the host's eviction threshold so inserting all
// new definitions at the start of a packet never evicts an existing entry that
// is still referenced later in the same packet.
const GUEST_RETAINED_ENTRIES: usize = MAX_RETAINED_ENTRIES + 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    RawBincode,
    RawZstd1,
    RawDeflate1,
    RetainedBincode,
    Compact,
    RetainedCompact,
    RetainedCompactZstd1,
    RetainedCompactDeflate1,
    RetainedCompactDelta,
}

impl Method {
    pub const ALL: [Self; 9] = [
        Self::RawBincode,
        Self::RawZstd1,
        Self::RawDeflate1,
        Self::RetainedBincode,
        Self::Compact,
        Self::RetainedCompact,
        Self::RetainedCompactZstd1,
        Self::RetainedCompactDeflate1,
        Self::RetainedCompactDelta,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::RawBincode => "raw_bincode",
            Self::RawZstd1 => "raw_zstd1",
            Self::RawDeflate1 => "raw_deflate1",
            Self::RetainedBincode => "retained_bincode",
            Self::Compact => "compact",
            Self::RetainedCompact => "retained_compact",
            Self::RetainedCompactZstd1 => "retained_compact_zstd1",
            Self::RetainedCompactDeflate1 => "retained_compact_deflate1",
            Self::RetainedCompactDelta => "retained_compact_delta",
        }
    }

    pub const fn uses_retained(self) -> bool {
        matches!(
            self,
            Self::RetainedBincode
                | Self::RetainedCompact
                | Self::RetainedCompactZstd1
                | Self::RetainedCompactDeflate1
                | Self::RetainedCompactDelta
        )
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RetainedStats {
    pub defs_sent: usize,
    pub refs_sent: usize,
    pub def_bytes: usize,
}

/// Host-side retained geometry cache tracking which `Arc<PolygonGeometry>`
/// instances have already been sent to a guest station.
pub struct HostGeometryCache {
    next_id: u32,
    by_ptr: HashMap<usize, (u32, Weak<PolygonGeometry>)>,
    lru: VecDeque<(u32, usize)>,
}

impl Default for HostGeometryCache {
    fn default() -> Self {
        Self {
            next_id: 1,
            by_ptr: HashMap::new(),
            lru: VecDeque::new(),
        }
    }
}

impl HostGeometryCache {
    pub fn reset(&mut self) {
        self.next_id = 1;
        self.by_ptr.clear();
        self.lru.clear();
    }

    /// Returns `(id, is_new)`. When `is_new` is true, the caller must include
    /// the definition in the outgoing packet.
    fn intern(&mut self, geometry: &Arc<PolygonGeometry>) -> (u32, bool) {
        let ptr = Arc::as_ptr(geometry) as usize;
        if let Some((id, weak)) = self.by_ptr.get(&ptr)
            && weak
                .upgrade()
                .is_some_and(|live| Arc::ptr_eq(&live, geometry))
        {
            let id = *id;
            if let Some(pos) = self.lru.iter().position(|(k, _)| *k == id) {
                self.lru.remove(pos);
            }
            self.lru.push_back((id, ptr));
            return (id, false);
        }

        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        while self.lru.len() >= MAX_RETAINED_ENTRIES {
            if let Some((evict_id, evict_ptr)) = self.lru.pop_front()
                && self
                    .by_ptr
                    .get(&evict_ptr)
                    .is_some_and(|(cur, _)| *cur == evict_id)
            {
                self.by_ptr.remove(&evict_ptr);
            }
        }
        self.by_ptr.insert(ptr, (id, Arc::downgrade(geometry)));
        self.lru.push_back((id, ptr));
        (id, true)
    }
}

/// Guest-side retained geometry store keyed by host-assigned `u32` IDs.
#[derive(Default)]
pub struct GuestGeometryCache {
    by_id: HashMap<u32, Arc<PolygonGeometry>>,
    lru: VecDeque<u32>,
}

impl GuestGeometryCache {
    pub fn reset(&mut self) {
        self.by_id.clear();
        self.lru.clear();
    }

    fn insert(&mut self, id: u32, geometry: Arc<PolygonGeometry>) {
        if self.by_id.contains_key(&id) {
            if let Some(pos) = self.lru.iter().position(|k| *k == id) {
                self.lru.remove(pos);
            }
        } else {
            while self.lru.len() >= GUEST_RETAINED_ENTRIES {
                if let Some(old) = self.lru.pop_front() {
                    self.by_id.remove(&old);
                }
            }
        }
        self.by_id.insert(id, geometry);
        self.lru.push_back(id);
    }

    fn get(&mut self, id: u32) -> Result<Arc<PolygonGeometry>, String> {
        let geom = self
            .by_id
            .get(&id)
            .cloned()
            .ok_or_else(|| format!("missing retained geometry id {id}"))?;
        if let Some(pos) = self.lru.iter().position(|k| *k == id) {
            self.lru.remove(pos);
        }
        self.lru.push_back(id);
        Ok(geom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireGeometryRef {
    layer: u16,
    insert_at: u32,
    id: u32,
    pos_x: f32,
    pos_y: f32,
    angle: f32,
}

#[derive(Debug, Serialize, Deserialize)]
struct WireGeometryDef {
    id: u32,
    polygons: Vec<RenderPolygon>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RetainedBincodePacket {
    defs: Vec<WireGeometryDef>,
    frames: Vec<RetainedBincodeFrame>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RetainedBincodeFrame {
    camera: Camera2,
    layers: Vec<RenderLayer>,
    refs: Vec<WireGeometryRef>,
}

struct StrippedFrame<'a> {
    camera: Camera2,
    layers: Vec<(i32, Vec<&'a RenderPrimitive>)>,
    refs: Vec<WireGeometryRef>,
}

/// Extract valid, non-overlapping `geometry_hints` ranges from `frames` and
/// register any unseen definitions in `cache`.
fn strip_retained<'a>(
    frames: &'a [RenderFrame],
    cache: &mut HostGeometryCache,
) -> (Vec<(u32, Arc<PolygonGeometry>)>, Vec<StrippedFrame<'a>>) {
    let mut defs = Vec::new();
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
                let (id, is_new) = cache.intern(&hint.geometry);
                if is_new {
                    defs.push((id, Arc::clone(&hint.geometry)));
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
    (defs, out_frames)
}

fn expand_refs_into_frame(
    camera: Camera2,
    mut layers: Vec<RenderLayer>,
    refs: &[WireGeometryRef],
    cache: &mut GuestGeometryCache,
    expand_world_polygons: bool,
) -> Result<RenderFrame, String> {
    let mut hints = Vec::with_capacity(refs.len());
    if !expand_world_polygons {
        for r in refs {
            let geom = cache.get(r.id)?;
            hints.push(PolygonGeometryHint {
                layer: r.layer as usize,
                first: r.insert_at as usize,
                geometry: geom,
                position: RenderPoint::new(r.pos_x, r.pos_y),
                angle: r.angle,
            });
        }
        return Ok(RenderFrame {
            camera,
            layers,
            geometry_hints: hints,
            retained_groups: Vec::new(),
        });
    }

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
            extra += geom.len();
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
            let (sin_a, cos_a) = libm::sincosf(r.angle);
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

// ---------- Binary cursor helpers ----------

fn write_varint(buf: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        buf.push(((v as u8) & 0x7f) | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

fn read_varint(slice: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut out = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *slice
            .get(*pos)
            .ok_or_else(|| "unexpected EOF in varint".to_string())?;
        *pos += 1;
        out |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok(out);
        }
        shift += 7;
        if shift >= 64 {
            return Err("varint overflow".into());
        }
    }
}

fn zigzag_i32(v: i32) -> u64 {
    ((v << 1) ^ (v >> 31)) as u32 as u64
}

fn unzigzag_i32(v: u64) -> i32 {
    let v = v as u32;
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

fn write_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn read_f32(slice: &[u8], pos: &mut usize) -> Result<f32, String> {
    let bytes: [u8; 4] = slice
        .get(*pos..*pos + 4)
        .ok_or_else(|| "unexpected EOF in f32".to_string())?
        .try_into()
        .unwrap();
    *pos += 4;
    Ok(f32::from_le_bytes(bytes))
}

fn write_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn read_i16(slice: &[u8], pos: &mut usize) -> Result<i16, String> {
    let bytes: [u8; 2] = slice
        .get(*pos..*pos + 2)
        .ok_or_else(|| "unexpected EOF in i16".to_string())?
        .try_into()
        .unwrap();
    *pos += 2;
    Ok(i16::from_le_bytes(bytes))
}

fn write_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn read_u16(slice: &[u8], pos: &mut usize) -> Result<u16, String> {
    let bytes: [u8; 2] = slice
        .get(*pos..*pos + 2)
        .ok_or_else(|| "unexpected EOF in u16".to_string())?
        .try_into()
        .unwrap();
    *pos += 2;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u8(slice: &[u8], pos: &mut usize) -> Result<u8, String> {
    let b = *slice
        .get(*pos)
        .ok_or_else(|| "unexpected EOF in u8".to_string())?;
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
    let bytes: [u8; 4] = slice
        .get(*pos..*pos + 4)
        .ok_or_else(|| "unexpected EOF in rgba".to_string())?
        .try_into()
        .unwrap();
    *pos += 4;
    Ok(bytes)
}

fn pack_width(w: f32) -> u16 {
    (w.clamp(0.0, 1023.98) * 64.0).round() as u16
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
    let id = read_varint(slice, pos)? as u32;
    let count = read_varint(slice, pos)? as usize;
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
        let npts = read_varint(slice, pos)? as usize;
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

// ---------- Compact Layer Encoder/Decoder ----------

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
                let mut wide = false;
                for pt in &p.points {
                    if let Some(q) = quantize_point(*pt, camera) {
                        qpts.push(q);
                    } else {
                        wide = true;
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
                if wide {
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
                if !wide {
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
                write_varint(buf, t.text.len() as u64);
                buf.extend_from_slice(t.text.as_bytes());
            }
        }
    }
}

fn decode_compact_layer(
    slice: &[u8],
    pos: &mut usize,
    camera: Camera2,
) -> Result<Vec<RenderPrimitive>, String> {
    let count = read_varint(slice, pos)? as usize;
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
                prims.push(RenderPrimitive::Line(RenderLine::new(
                    start,
                    end,
                    Stroke::new(unpack_rgba(rgba), unpack_width(w)),
                )));
            }
            2 => {
                let fill = if bit2 {
                    let rgba = if reuse_fill {
                        prev_fill.ok_or("poly missing prev_fill")?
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
                        prev_stroke.ok_or("poly missing prev_stroke")?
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
                let npts = read_varint(slice, pos)? as usize;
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
                let len = read_varint(slice, pos)? as usize;
                let bytes = slice
                    .get(*pos..*pos + len)
                    .ok_or_else(|| "unexpected EOF in text".to_string())?;
                *pos += len;
                let text =
                    String::from_utf8(bytes.to_vec()).map_err(|e| format!("utf8 text: {e}"))?;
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

fn encode_compact_packet(
    frames: &[RenderFrame],
    cache: Option<&mut HostGeometryCache>,
) -> (Vec<u8>, RetainedStats) {
    let mut buf = Vec::with_capacity(4096);
    let mut stats = RetainedStats::default();
    if let Some(cache) = cache {
        let (defs, stripped) = strip_retained(frames, cache);
        stats.defs_sent = defs.len();
        write_varint(&mut buf, defs.len() as u64);
        let before_defs = buf.len();
        for (id, geom) in &defs {
            encode_compact_def(&mut buf, *id, geom);
        }
        stats.def_bytes = buf.len() - before_defs;
        write_varint(&mut buf, stripped.len() as u64);
        for f in &stripped {
            write_f32(&mut buf, f.camera.center.x);
            write_f32(&mut buf, f.camera.center.y);
            write_f32(&mut buf, f.camera.height);
            write_varint(&mut buf, f.refs.len() as u64);
            stats.refs_sent += f.refs.len();
            for r in &f.refs {
                write_varint(&mut buf, u64::from(r.layer));
                write_varint(&mut buf, u64::from(r.insert_at));
                write_varint(&mut buf, u64::from(r.id));
                write_f32(&mut buf, r.pos_x);
                write_f32(&mut buf, r.pos_y);
                write_f32(&mut buf, r.angle);
            }
            write_varint(&mut buf, f.layers.len() as u64);
            for (z, prims) in &f.layers {
                write_varint(&mut buf, zigzag_i32(*z));
                encode_compact_layer(&mut buf, f.camera, prims);
            }
        }
    } else {
        write_varint(&mut buf, 0);
        write_varint(&mut buf, frames.len() as u64);
        for f in frames {
            write_f32(&mut buf, f.camera.center.x);
            write_f32(&mut buf, f.camera.center.y);
            write_f32(&mut buf, f.camera.height);
            write_varint(&mut buf, 0);
            write_varint(&mut buf, f.layers.len() as u64);
            for layer in &f.layers {
                write_varint(&mut buf, zigzag_i32(layer.z));
                let prims: Vec<&RenderPrimitive> = layer.primitives.iter().collect();
                encode_compact_layer(&mut buf, f.camera, &prims);
            }
        }
    }
    (buf, stats)
}

fn decode_compact_packet(
    slice: &[u8],
    cache: &mut GuestGeometryCache,
    expand_world_polygons: bool,
) -> Result<Vec<RenderFrame>, String> {
    let mut pos = 0usize;
    let def_count = read_varint(slice, &mut pos)? as usize;
    for _ in 0..def_count {
        let (id, geom) = decode_compact_def(slice, &mut pos)?;
        cache.insert(id, geom);
    }
    let frame_count = read_varint(slice, &mut pos)? as usize;
    let mut frames = Vec::with_capacity(frame_count);
    for _ in 0..frame_count {
        let cx = read_f32(slice, &mut pos)?;
        let cy = read_f32(slice, &mut pos)?;
        let h = read_f32(slice, &mut pos)?;
        let camera = Camera2::new(RenderPoint::new(cx, cy), h);
        let ref_count = read_varint(slice, &mut pos)? as usize;
        let mut refs = Vec::with_capacity(ref_count);
        for _ in 0..ref_count {
            let layer = read_varint(slice, &mut pos)? as u16;
            let insert_at = read_varint(slice, &mut pos)? as u32;
            let id = read_varint(slice, &mut pos)? as u32;
            let pos_x = read_f32(slice, &mut pos)?;
            let pos_y = read_f32(slice, &mut pos)?;
            let angle = read_f32(slice, &mut pos)?;
            refs.push(WireGeometryRef {
                layer,
                insert_at,
                id,
                pos_x,
                pos_y,
                angle,
            });
        }
        let layer_count = read_varint(slice, &mut pos)? as usize;
        let mut layers = Vec::with_capacity(layer_count);
        for _ in 0..layer_count {
            let z = unzigzag_i32(read_varint(slice, &mut pos)?);
            let primitives = decode_compact_layer(slice, &mut pos, camera)?;
            layers.push(RenderLayer { z, primitives });
        }
        frames.push(expand_refs_into_frame(
            camera,
            layers,
            &refs,
            cache,
            expand_world_polygons,
        )?);
    }
    Ok(frames)
}

// ---------- Delta Layer State ("sending only what changed") ----------

#[derive(Clone, Copy, PartialEq, Eq)]
struct QuantCircle {
    cx: i16,
    cy: i16,
    r: u16,
    fill: Option<[u8; 4]>,
    stroke: Option<([u8; 4], u16)>,
}

#[derive(Clone, PartialEq, Eq)]
struct QuantPoly {
    pts: Vec<(i16, i16)>,
    fill: Option<[u8; 4]>,
    stroke: Option<([u8; 4], u16)>,
}

#[derive(Clone)]
enum DeltaLayerContent {
    Circles(Vec<QuantCircle>),
    Polygons(Vec<QuantPoly>),
    Other,
}

#[derive(Clone)]
struct DeltaLayerState {
    z: i32,
    camera_bits: [u32; 3],
    raw_bytes: Vec<u8>,
    content: DeltaLayerContent,
}

#[derive(Default)]
pub struct DeltaHostState {
    prev_frames: Vec<Vec<DeltaLayerState>>,
}

#[derive(Default)]
pub struct DeltaGuestState {
    prev_frames: Vec<Vec<(i32, Vec<RenderPrimitive>, DeltaLayerContent)>>,
}

impl DeltaHostState {
    pub fn reset(&mut self) {
        self.prev_frames.clear();
    }
}

impl DeltaGuestState {
    pub fn reset(&mut self) {
        self.prev_frames.clear();
    }
}

fn camera_bits(c: Camera2) -> [u32; 3] {
    [
        c.center.x.to_bits(),
        c.center.y.to_bits(),
        c.height.to_bits(),
    ]
}

fn try_quant_circles(camera: Camera2, prims: &[&RenderPrimitive]) -> Option<Vec<QuantCircle>> {
    if prims.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(prims.len());
    for p in prims {
        let RenderPrimitive::Circle(c) = p else {
            return None;
        };
        let (cx, cy) = quantize_point(c.center, camera)?;
        let r = quantize_radius(c.radius, camera)?;
        out.push(QuantCircle {
            cx,
            cy,
            r,
            fill: c.fill.map(|f| pack_rgba(f.color)),
            stroke: c.stroke.map(|s| (pack_rgba(s.color), pack_width(s.width))),
        });
    }
    Some(out)
}

fn try_quant_polys(camera: Camera2, prims: &[&RenderPrimitive]) -> Option<Vec<QuantPoly>> {
    if prims.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(prims.len());
    for p in prims {
        let RenderPrimitive::Polygon(poly) = p else {
            return None;
        };
        let mut pts = Vec::with_capacity(poly.points.len());
        for pt in &poly.points {
            pts.push(quantize_point(*pt, camera)?);
        }
        out.push(QuantPoly {
            pts,
            fill: poly.fill.map(|f| pack_rgba(f.color)),
            stroke: poly
                .stroke
                .map(|s| (pack_rgba(s.color), pack_width(s.width))),
        });
    }
    Some(out)
}

fn encode_retained_compact_delta(
    frames: &[RenderFrame],
    geom_cache: &mut HostGeometryCache,
    delta_state: &mut DeltaHostState,
) -> (Vec<u8>, RetainedStats) {
    let mut buf = Vec::with_capacity(4096);
    let mut stats = RetainedStats::default();
    let (defs, stripped) = strip_retained(frames, geom_cache);
    stats.defs_sent = defs.len();
    write_varint(&mut buf, defs.len() as u64);
    let before_defs = buf.len();
    for (id, geom) in &defs {
        encode_compact_def(&mut buf, *id, geom);
    }
    stats.def_bytes = buf.len() - before_defs;

    let mut next_prev_frames = Vec::with_capacity(stripped.len());
    write_varint(&mut buf, stripped.len() as u64);

    for (f_idx, f) in stripped.iter().enumerate() {
        write_f32(&mut buf, f.camera.center.x);
        write_f32(&mut buf, f.camera.center.y);
        write_f32(&mut buf, f.camera.height);
        let cam_bits = camera_bits(f.camera);
        write_varint(&mut buf, f.refs.len() as u64);
        stats.refs_sent += f.refs.len();
        for r in &f.refs {
            write_varint(&mut buf, u64::from(r.layer));
            write_varint(&mut buf, u64::from(r.insert_at));
            write_varint(&mut buf, u64::from(r.id));
            write_f32(&mut buf, r.pos_x);
            write_f32(&mut buf, r.pos_y);
            write_f32(&mut buf, r.angle);
        }
        write_varint(&mut buf, f.layers.len() as u64);
        let prev_layers = delta_state.prev_frames.get(f_idx);
        let mut next_layers = Vec::with_capacity(f.layers.len());

        for (z, prims) in &f.layers {
            write_varint(&mut buf, zigzag_i32(*z));
            let mut raw = Vec::new();
            encode_compact_layer(&mut raw, f.camera, prims);

            let prev = prev_layers.and_then(|ls| ls.iter().find(|l| l.z == *z));
            if let Some(prev) = prev
                && prev.camera_bits == cam_bits
                && prev.raw_bytes == raw
            {
                // Mode 0: identical layer (unchanged camera & compact bytes).
                buf.push(0);
                next_layers.push(prev.clone());
                continue;
            }

            let content = if let Some(cs) = try_quant_circles(f.camera, prims) {
                DeltaLayerContent::Circles(cs)
            } else if let Some(ps) = try_quant_polys(f.camera, prims) {
                DeltaLayerContent::Polygons(ps)
            } else {
                DeltaLayerContent::Other
            };

            match (&content, prev.map(|p| &p.content)) {
                (DeltaLayerContent::Circles(cur), Some(DeltaLayerContent::Circles(old)))
                    if cur.len() == old.len() =>
                {
                    // Mode 1: per-circle delta.
                    buf.push(1);
                    write_varint(&mut buf, cur.len() as u64);
                    for (c, o) in cur.iter().zip(old.iter()) {
                        let dx = i32::from(c.cx) - i32::from(o.cx);
                        let dy = i32::from(c.cy) - i32::from(o.cy);
                        let dr = i32::from(c.r) - i32::from(o.r);
                        let mut mask = 0u8;
                        if dx != 0 {
                            mask |= 1 << 0;
                        }
                        if dy != 0 {
                            mask |= 1 << 1;
                        }
                        if dr != 0 {
                            mask |= 1 << 2;
                        }
                        if c.fill != o.fill {
                            mask |= 1 << 3;
                            if c.fill.is_some() {
                                mask |= 1 << 4;
                            }
                        }
                        if c.stroke != o.stroke {
                            mask |= 1 << 5;
                            if c.stroke.is_some() {
                                mask |= 1 << 6;
                            }
                        }
                        buf.push(mask);
                        if dx != 0 {
                            write_varint(&mut buf, zigzag_i32(dx));
                        }
                        if dy != 0 {
                            write_varint(&mut buf, zigzag_i32(dy));
                        }
                        if dr != 0 {
                            write_varint(&mut buf, zigzag_i32(dr));
                        }
                        if c.fill != o.fill
                            && let Some(rgba) = c.fill
                        {
                            buf.extend_from_slice(&rgba);
                        }
                        if c.stroke != o.stroke
                            && let Some((rgba, w)) = c.stroke
                        {
                            buf.extend_from_slice(&rgba);
                            write_u16(&mut buf, w);
                        }
                    }
                }
                (DeltaLayerContent::Polygons(cur), Some(DeltaLayerContent::Polygons(old)))
                    if cur.len() == old.len()
                        && cur
                            .iter()
                            .zip(old.iter())
                            .all(|(a, b)| a.pts.len() == b.pts.len()) =>
                {
                    // Mode 2: per-polygon delta.
                    buf.push(2);
                    write_varint(&mut buf, cur.len() as u64);
                    for (c, o) in cur.iter().zip(old.iter()) {
                        let pts_same = c.pts == o.pts;
                        let mut mask = 0u8;
                        if !pts_same {
                            mask |= 1 << 0;
                        }
                        if c.fill != o.fill {
                            mask |= 1 << 1;
                            if c.fill.is_some() {
                                mask |= 1 << 2;
                            }
                        }
                        if c.stroke != o.stroke {
                            mask |= 1 << 3;
                            if c.stroke.is_some() {
                                mask |= 1 << 4;
                            }
                        }
                        buf.push(mask);
                        if !pts_same {
                            for (&(cx, cy), &(ox, oy)) in c.pts.iter().zip(o.pts.iter()) {
                                write_varint(&mut buf, zigzag_i32(i32::from(cx) - i32::from(ox)));
                                write_varint(&mut buf, zigzag_i32(i32::from(cy) - i32::from(oy)));
                            }
                        }
                        if c.fill != o.fill
                            && let Some(rgba) = c.fill
                        {
                            buf.extend_from_slice(&rgba);
                        }
                        if c.stroke != o.stroke
                            && let Some((rgba, w)) = c.stroke
                        {
                            buf.extend_from_slice(&rgba);
                            write_u16(&mut buf, w);
                        }
                    }
                }
                _ => {
                    // Mode 3: full compact layer.
                    buf.push(3);
                    buf.extend_from_slice(&raw);
                }
            }
            next_layers.push(DeltaLayerState {
                z: *z,
                camera_bits: cam_bits,
                raw_bytes: raw,
                content,
            });
        }
        next_prev_frames.push(next_layers);
    }
    delta_state.prev_frames = next_prev_frames;
    (buf, stats)
}

fn decode_retained_compact_delta(
    slice: &[u8],
    geom_cache: &mut GuestGeometryCache,
    delta_state: &mut DeltaGuestState,
    expand_world_polygons: bool,
) -> Result<Vec<RenderFrame>, String> {
    let mut pos = 0usize;
    let def_count = read_varint(slice, &mut pos)? as usize;
    for _ in 0..def_count {
        let (id, geom) = decode_compact_def(slice, &mut pos)?;
        geom_cache.insert(id, geom);
    }
    let frame_count = read_varint(slice, &mut pos)? as usize;
    let mut frames = Vec::with_capacity(frame_count);
    let mut next_prev_frames = Vec::with_capacity(frame_count);

    for f_idx in 0..frame_count {
        let cx = read_f32(slice, &mut pos)?;
        let cy = read_f32(slice, &mut pos)?;
        let h = read_f32(slice, &mut pos)?;
        let camera = Camera2::new(RenderPoint::new(cx, cy), h);
        let ref_count = read_varint(slice, &mut pos)? as usize;
        let mut refs = Vec::with_capacity(ref_count);
        for _ in 0..ref_count {
            refs.push(WireGeometryRef {
                layer: read_varint(slice, &mut pos)? as u16,
                insert_at: read_varint(slice, &mut pos)? as u32,
                id: read_varint(slice, &mut pos)? as u32,
                pos_x: read_f32(slice, &mut pos)?,
                pos_y: read_f32(slice, &mut pos)?,
                angle: read_f32(slice, &mut pos)?,
            });
        }
        let layer_count = read_varint(slice, &mut pos)? as usize;
        let mut layers = Vec::with_capacity(layer_count);
        let mut next_layers = Vec::with_capacity(layer_count);
        let prev_layers = delta_state.prev_frames.get(f_idx);

        for _ in 0..layer_count {
            let z = unzigzag_i32(read_varint(slice, &mut pos)?);
            let mode = read_u8(slice, &mut pos)?;
            let prev = prev_layers.and_then(|ls| ls.iter().find(|(pz, _, _)| *pz == z));
            let (prims, content) = match mode {
                0 => {
                    let (_, prev_prims, prev_content) =
                        prev.ok_or("delta mode 0 without previous layer")?;
                    (prev_prims.clone(), prev_content.clone())
                }
                1 => {
                    let count = read_varint(slice, &mut pos)? as usize;
                    let (_, _, DeltaLayerContent::Circles(old)) =
                        prev.ok_or("delta mode 1 without previous circle layer")?
                    else {
                        return Err("delta mode 1 prev mismatch".into());
                    };
                    if old.len() != count {
                        return Err("delta mode 1 count mismatch".into());
                    }
                    let mut next_cs = Vec::with_capacity(count);
                    let mut prims = Vec::with_capacity(count);
                    for o in old {
                        let mask = read_u8(slice, &mut pos)?;
                        let cx = if (mask & (1 << 0)) != 0 {
                            (i32::from(o.cx) + unzigzag_i32(read_varint(slice, &mut pos)?)) as i16
                        } else {
                            o.cx
                        };
                        let cy = if (mask & (1 << 1)) != 0 {
                            (i32::from(o.cy) + unzigzag_i32(read_varint(slice, &mut pos)?)) as i16
                        } else {
                            o.cy
                        };
                        let r = if (mask & (1 << 2)) != 0 {
                            (i32::from(o.r) + unzigzag_i32(read_varint(slice, &mut pos)?)) as u16
                        } else {
                            o.r
                        };
                        let fill = if (mask & (1 << 3)) != 0 {
                            if (mask & (1 << 4)) != 0 {
                                Some(read_rgba(slice, &mut pos)?)
                            } else {
                                None
                            }
                        } else {
                            o.fill
                        };
                        let stroke = if (mask & (1 << 5)) != 0 {
                            if (mask & (1 << 6)) != 0 {
                                let rgba = read_rgba(slice, &mut pos)?;
                                let w = read_u16(slice, &mut pos)?;
                                Some((rgba, w))
                            } else {
                                None
                            }
                        } else {
                            o.stroke
                        };
                        next_cs.push(QuantCircle {
                            cx,
                            cy,
                            r,
                            fill,
                            stroke,
                        });
                        prims.push(RenderPrimitive::Circle(RenderCircle {
                            center: dequantize_point(cx, cy, camera),
                            radius: dequantize_radius(r, camera),
                            fill: fill.map(|rgba| Fill::new(unpack_rgba(rgba))),
                            stroke: stroke
                                .map(|(rgba, w)| Stroke::new(unpack_rgba(rgba), unpack_width(w))),
                        }));
                    }
                    (prims, DeltaLayerContent::Circles(next_cs))
                }
                2 => {
                    let count = read_varint(slice, &mut pos)? as usize;
                    let (_, _, DeltaLayerContent::Polygons(old)) =
                        prev.ok_or("delta mode 2 without previous poly layer")?
                    else {
                        return Err("delta mode 2 prev mismatch".into());
                    };
                    if old.len() != count {
                        return Err("delta mode 2 count mismatch".into());
                    }
                    let mut next_ps = Vec::with_capacity(count);
                    let mut prims = Vec::with_capacity(count);
                    for o in old {
                        let mask = read_u8(slice, &mut pos)?;
                        let pts = if (mask & (1 << 0)) != 0 {
                            let mut pts = Vec::with_capacity(o.pts.len());
                            for &(ox, oy) in &o.pts {
                                let dx = unzigzag_i32(read_varint(slice, &mut pos)?);
                                let dy = unzigzag_i32(read_varint(slice, &mut pos)?);
                                pts.push((
                                    (i32::from(ox) + dx) as i16,
                                    (i32::from(oy) + dy) as i16,
                                ));
                            }
                            pts
                        } else {
                            o.pts.clone()
                        };
                        let fill = if (mask & (1 << 1)) != 0 {
                            if (mask & (1 << 2)) != 0 {
                                Some(read_rgba(slice, &mut pos)?)
                            } else {
                                None
                            }
                        } else {
                            o.fill
                        };
                        let stroke = if (mask & (1 << 3)) != 0 {
                            if (mask & (1 << 4)) != 0 {
                                let rgba = read_rgba(slice, &mut pos)?;
                                let w = read_u16(slice, &mut pos)?;
                                Some((rgba, w))
                            } else {
                                None
                            }
                        } else {
                            o.stroke
                        };
                        let world_pts = pts
                            .iter()
                            .map(|&(qx, qy)| dequantize_point(qx, qy, camera))
                            .collect();
                        next_ps.push(QuantPoly { pts, fill, stroke });
                        prims.push(RenderPrimitive::Polygon(RenderPolygon {
                            points: world_pts,
                            fill: fill.map(|rgba| Fill::new(unpack_rgba(rgba))),
                            stroke: stroke
                                .map(|(rgba, w)| Stroke::new(unpack_rgba(rgba), unpack_width(w))),
                        }));
                    }
                    (prims, DeltaLayerContent::Polygons(next_ps))
                }
                3 => {
                    let prims = decode_compact_layer(slice, &mut pos, camera)?;
                    let refs_slice: Vec<&RenderPrimitive> = prims.iter().collect();
                    let content = if let Some(cs) = try_quant_circles(camera, &refs_slice) {
                        DeltaLayerContent::Circles(cs)
                    } else if let Some(ps) = try_quant_polys(camera, &refs_slice) {
                        DeltaLayerContent::Polygons(ps)
                    } else {
                        DeltaLayerContent::Other
                    };
                    (prims, content)
                }
                other => return Err(format!("unknown delta layer mode {other}")),
            };
            next_layers.push((z, prims.clone(), content));
            layers.push(RenderLayer {
                z,
                primitives: prims,
            });
        }
        next_prev_frames.push(next_layers);
        frames.push(expand_refs_into_frame(
            camera,
            layers,
            &refs,
            geom_cache,
            expand_world_polygons,
        )?);
    }
    delta_state.prev_frames = next_prev_frames;
    Ok(frames)
}

// ---------- Compression wrappers ----------

pub struct CodecHarness {
    zstd_comp: zstd::bulk::Compressor<'static>,
    zstd_decomp: zstd::bulk::Decompressor<'static>,
    host_retained_bincode: HostGeometryCache,
    guest_retained_bincode: GuestGeometryCache,
    host_retained_compact: HostGeometryCache,
    guest_retained_compact: GuestGeometryCache,
    host_retained_compact_zstd: HostGeometryCache,
    guest_retained_compact_zstd: GuestGeometryCache,
    host_retained_compact_deflate: HostGeometryCache,
    guest_retained_compact_deflate: GuestGeometryCache,
    host_delta_geom: HostGeometryCache,
    guest_delta_geom: GuestGeometryCache,
    host_delta: DeltaHostState,
    guest_delta: DeltaGuestState,
}

impl CodecHarness {
    pub fn new() -> Self {
        Self {
            zstd_comp: zstd::bulk::Compressor::new(1).expect("zstd compressor"),
            zstd_decomp: zstd::bulk::Decompressor::new().expect("zstd decompressor"),
            host_retained_bincode: HostGeometryCache::default(),
            guest_retained_bincode: GuestGeometryCache::default(),
            host_retained_compact: HostGeometryCache::default(),
            guest_retained_compact: GuestGeometryCache::default(),
            host_retained_compact_zstd: HostGeometryCache::default(),
            guest_retained_compact_zstd: GuestGeometryCache::default(),
            host_retained_compact_deflate: HostGeometryCache::default(),
            guest_retained_compact_deflate: GuestGeometryCache::default(),
            host_delta_geom: HostGeometryCache::default(),
            guest_delta_geom: GuestGeometryCache::default(),
            host_delta: DeltaHostState::default(),
            guest_delta: DeltaGuestState::default(),
        }
    }

    pub fn reset(&mut self) {
        self.host_retained_bincode.reset();
        self.guest_retained_bincode.reset();
        self.host_retained_compact.reset();
        self.guest_retained_compact.reset();
        self.host_retained_compact_zstd.reset();
        self.guest_retained_compact_zstd.reset();
        self.host_retained_compact_deflate.reset();
        self.guest_retained_compact_deflate.reset();
        self.host_delta_geom.reset();
        self.guest_delta_geom.reset();
        self.host_delta.reset();
        self.guest_delta.reset();
    }

    fn zstd_wrap(&mut self, raw: &[u8]) -> Vec<u8> {
        let compressed = self.zstd_comp.compress(raw).expect("zstd compress");
        let mut out = Vec::with_capacity(4 + compressed.len());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&compressed);
        out
    }

    fn zstd_unwrap(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let len = u32::from_le_bytes(
            bytes
                .get(..4)
                .ok_or("zstd payload missing length")?
                .try_into()
                .unwrap(),
        ) as usize;
        self.zstd_decomp
            .decompress(&bytes[4..], len)
            .map_err(|e| format!("zstd decompress: {e}"))
    }

    fn deflate_wrap(raw: &[u8]) -> Vec<u8> {
        let mut enc =
            DeflateEncoder::new(Vec::with_capacity(raw.len() / 2 + 8), Compression::fast());
        enc.write_all(raw).expect("deflate write");
        enc.finish().expect("deflate finish")
    }

    fn deflate_unwrap(bytes: &[u8]) -> Result<Vec<u8>, String> {
        let mut dec = DeflateDecoder::new(bytes);
        let mut out = Vec::with_capacity(bytes.len() * 3);
        dec.read_to_end(&mut out)
            .map_err(|e| format!("deflate decompress: {e}"))?;
        Ok(out)
    }

    pub fn encode(&mut self, method: Method, frames: &[RenderFrame]) -> (Vec<u8>, RetainedStats) {
        match method {
            Method::RawBincode => (
                bincode::serialize(frames).expect("bincode serialize"),
                RetainedStats::default(),
            ),
            Method::RawZstd1 => {
                let raw = bincode::serialize(frames).expect("bincode serialize");
                (self.zstd_wrap(&raw), RetainedStats::default())
            }
            Method::RawDeflate1 => {
                let raw = bincode::serialize(frames).expect("bincode serialize");
                (Self::deflate_wrap(&raw), RetainedStats::default())
            }
            Method::RetainedBincode => {
                let (defs, stripped) = strip_retained(frames, &mut self.host_retained_bincode);
                let mut stats = RetainedStats {
                    defs_sent: defs.len(),
                    refs_sent: stripped.iter().map(|f| f.refs.len()).sum(),
                    def_bytes: 0,
                };
                let wire_defs: Vec<WireGeometryDef> = defs
                    .into_iter()
                    .map(|(id, g)| WireGeometryDef {
                        id,
                        polygons: g.polygons().to_vec(),
                    })
                    .collect();
                if !wire_defs.is_empty() {
                    stats.def_bytes = bincode::serialized_size(&wire_defs).unwrap_or(0) as usize;
                }
                let wire_frames: Vec<RetainedBincodeFrame> = stripped
                    .into_iter()
                    .map(|f| RetainedBincodeFrame {
                        camera: f.camera,
                        layers: f
                            .layers
                            .into_iter()
                            .map(|(z, ps)| RenderLayer {
                                z,
                                primitives: ps.into_iter().cloned().collect(),
                            })
                            .collect(),
                        refs: f.refs,
                    })
                    .collect();
                let packet = RetainedBincodePacket {
                    defs: wire_defs,
                    frames: wire_frames,
                };
                (
                    bincode::serialize(&packet).expect("retained bincode"),
                    stats,
                )
            }
            Method::Compact => encode_compact_packet(frames, None),
            Method::RetainedCompact => {
                encode_compact_packet(frames, Some(&mut self.host_retained_compact))
            }
            Method::RetainedCompactZstd1 => {
                let (raw, stats) =
                    encode_compact_packet(frames, Some(&mut self.host_retained_compact_zstd));
                (self.zstd_wrap(&raw), stats)
            }
            Method::RetainedCompactDeflate1 => {
                let (raw, stats) =
                    encode_compact_packet(frames, Some(&mut self.host_retained_compact_deflate));
                (Self::deflate_wrap(&raw), stats)
            }
            Method::RetainedCompactDelta => {
                let (raw, stats) = encode_retained_compact_delta(
                    frames,
                    &mut self.host_delta_geom,
                    &mut self.host_delta,
                );
                (self.zstd_wrap(&raw), stats)
            }
        }
    }

    pub fn decode(
        &mut self,
        method: Method,
        bytes: &[u8],
        expand_world_polygons: bool,
    ) -> Result<Vec<RenderFrame>, String> {
        match method {
            Method::RawBincode => {
                bincode::deserialize(bytes).map_err(|e| format!("bincode deserialize: {e}"))
            }
            Method::RawZstd1 => {
                let raw = self.zstd_unwrap(bytes)?;
                bincode::deserialize(&raw).map_err(|e| format!("bincode deserialize: {e}"))
            }
            Method::RawDeflate1 => {
                let raw = Self::deflate_unwrap(bytes)?;
                bincode::deserialize(&raw).map_err(|e| format!("bincode deserialize: {e}"))
            }
            Method::RetainedBincode => {
                let packet: RetainedBincodePacket =
                    bincode::deserialize(bytes).map_err(|e| format!("retained bincode: {e}"))?;
                for def in packet.defs {
                    let geom = PolygonGeometry::new(def.polygons)?;
                    self.guest_retained_bincode.insert(def.id, Arc::new(geom));
                }
                let mut out = Vec::with_capacity(packet.frames.len());
                for f in packet.frames {
                    out.push(expand_refs_into_frame(
                        f.camera,
                        f.layers,
                        &f.refs,
                        &mut self.guest_retained_bincode,
                        expand_world_polygons,
                    )?);
                }
                Ok(out)
            }
            Method::Compact => {
                let mut dummy = GuestGeometryCache::default();
                decode_compact_packet(bytes, &mut dummy, expand_world_polygons)
            }
            Method::RetainedCompact => decode_compact_packet(
                bytes,
                &mut self.guest_retained_compact,
                expand_world_polygons,
            ),
            Method::RetainedCompactZstd1 => {
                let raw = self.zstd_unwrap(bytes)?;
                decode_compact_packet(
                    &raw,
                    &mut self.guest_retained_compact_zstd,
                    expand_world_polygons,
                )
            }
            Method::RetainedCompactDeflate1 => {
                let raw = Self::deflate_unwrap(bytes)?;
                decode_compact_packet(
                    &raw,
                    &mut self.guest_retained_compact_deflate,
                    expand_world_polygons,
                )
            }
            Method::RetainedCompactDelta => {
                let raw = self.zstd_unwrap(bytes)?;
                decode_retained_compact_delta(
                    &raw,
                    &mut self.guest_delta_geom,
                    &mut self.guest_delta,
                    expand_world_polygons,
                )
            }
        }
    }
}

/// Verify structural parity and return worst screen-space coordinate error in
/// pixels at `viewport_height` (e.g., 768.0).
pub fn verify_roundtrip(
    expected: &[RenderFrame],
    actual: &[RenderFrame],
    viewport_height: f32,
) -> Result<f32, String> {
    if expected.len() != actual.len() {
        return Err(format!(
            "frame count mismatch: {} vs {}",
            expected.len(),
            actual.len()
        ));
    }
    let mut max_px_err = 0.0f32;
    for (fi, (ef, af)) in expected.iter().zip(actual.iter()).enumerate() {
        if ef.layers.len() != af.layers.len() {
            return Err(format!(
                "frame {fi} layer count mismatch: {} vs {}",
                ef.layers.len(),
                af.layers.len()
            ));
        }
        let px_per_world = viewport_height / ef.camera.height.max(1e-6);
        for (li, (el, al)) in ef.layers.iter().zip(af.layers.iter()).enumerate() {
            if el.z != al.z || el.primitives.len() != al.primitives.len() {
                return Err(format!(
                    "frame {fi} layer {li} mismatch: z {} vs {}, len {} vs {}",
                    el.z,
                    al.z,
                    el.primitives.len(),
                    al.primitives.len()
                ));
            }
            for (ep, ap) in el.primitives.iter().zip(al.primitives.iter()) {
                match (ep, ap) {
                    (RenderPrimitive::Circle(a), RenderPrimitive::Circle(b)) => {
                        let d = libm::hypotf(a.center.x - b.center.x, a.center.y - b.center.y)
                            .max((a.radius - b.radius).abs())
                            * px_per_world;
                        max_px_err = max_px_err.max(d);
                    }
                    (RenderPrimitive::Line(a), RenderPrimitive::Line(b)) => {
                        let d1 = libm::hypotf(a.start.x - b.start.x, a.start.y - b.start.y);
                        let d2 = libm::hypotf(a.end.x - b.end.x, a.end.y - b.end.y);
                        max_px_err = max_px_err.max(d1.max(d2) * px_per_world);
                    }
                    (RenderPrimitive::Polygon(a), RenderPrimitive::Polygon(b)) => {
                        if a.points.len() != b.points.len() {
                            return Err("polygon vertex count mismatch".into());
                        }
                        for (pa, pb) in a.points.iter().zip(b.points.iter()) {
                            let d = libm::hypotf(pa.x - pb.x, pa.y - pb.y) * px_per_world;
                            max_px_err = max_px_err.max(d);
                        }
                    }
                    (RenderPrimitive::Text(a), RenderPrimitive::Text(b)) => {
                        if a.text != b.text || a.anchor != b.anchor {
                            return Err("text content/anchor mismatch".into());
                        }
                        let d =
                            libm::hypotf(a.position.x - b.position.x, a.position.y - b.position.y)
                                * px_per_world;
                        max_px_err = max_px_err.max(d);
                    }
                    _ => return Err("primitive kind mismatch".into()),
                }
            }
        }
    }
    Ok(max_px_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_geom(offset: f32) -> Arc<PolygonGeometry> {
        Arc::new(
            PolygonGeometry::new(vec![RenderPolygon {
                points: vec![
                    RenderPoint::new(offset, 0.0),
                    RenderPoint::new(offset + 2.0, 0.0),
                    RenderPoint::new(offset + 1.0, 2.0),
                ],
                fill: Some(Fill::new(RenderColor::rgb(0.4, 0.3, 0.2))),
                stroke: Some(Stroke::new(RenderColor::rgb(0.8, 0.7, 0.6), 1.5)),
            }])
            .unwrap(),
        )
    }

    #[test]
    fn all_methods_roundtrip_mixed_primitives_and_retained_churn() {
        let mut harness = CodecHarness::new();
        let camera = Camera2::new(RenderPoint::new(10.0, -5.0), 100.0);
        let hot = sample_geom(0.0);

        for step in 0..320usize {
            let fresh = sample_geom((step % 17) as f32 * 0.25);
            let mut frame = RenderFrame::new(camera);
            // Wide-coordinate sky rect tests f32 escape path.
            frame.push_primitive(
                -30,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        RenderPoint::new(-1000.0, -1000.0),
                        RenderPoint::new(1000.0, -1000.0),
                        RenderPoint::new(1000.0, 1000.0),
                        RenderPoint::new(-1000.0, 1000.0),
                    ],
                    RenderColor::rgb(0.05, 0.08, 0.12),
                )),
            );
            // Two retained geometry hints on layer -10: one hot, one churning.
            for (geom, px, py) in [(&hot, 5.0f32, 2.0f32), (&fresh, 12.0, -3.0)] {
                let first = frame
                    .layers
                    .iter()
                    .find(|l| l.z == -10)
                    .map_or(0, |l| l.primitives.len());
                for p in geom.polygons() {
                    let pts = p
                        .points
                        .iter()
                        .map(|pt| RenderPoint::new(pt.x + px, pt.y + py))
                        .collect();
                    frame.push_primitive(
                        -10,
                        RenderPrimitive::Polygon(RenderPolygon {
                            points: pts,
                            fill: p.fill,
                            stroke: p.stroke,
                        }),
                    );
                }
                let layer = frame.layers.iter().position(|l| l.z == -10).unwrap();
                frame.geometry_hints.push(PolygonGeometryHint {
                    layer,
                    first,
                    geometry: Arc::clone(geom),
                    position: RenderPoint::new(px, py),
                    angle: 0.0,
                });
            }
            // Moving circle, line, and text.
            frame.push_primitive(
                0,
                RenderPrimitive::Circle(RenderCircle {
                    center: RenderPoint::new(10.0 + (step % 5) as f32, -5.0),
                    radius: 2.5,
                    fill: Some(Fill::new(RenderColor::rgb(0.9, 0.2, 0.1))),
                    stroke: Some(Stroke::new(RenderColor::WHITE, 1.0)),
                }),
            );
            frame.push_primitive(
                5,
                RenderPrimitive::Line(RenderLine::new(
                    RenderPoint::new(0.0, 0.0),
                    RenderPoint::new(15.0, 10.0),
                    Stroke::new(RenderColor::YELLOW, 2.0),
                )),
            );
            frame.push_primitive(
                20,
                RenderPrimitive::Text(RenderText {
                    position: RenderPoint::new(10.0, 20.0),
                    text: format!("tick {step}"),
                    color: RenderColor::WHITE,
                    size: 14.0,
                    anchor: TextAnchor::Center,
                }),
            );

            let frames = vec![frame];
            for method in Method::ALL {
                let (encoded, _) = harness.encode(method, &frames);
                let decoded = harness.decode(method, &encoded, true).unwrap();
                let err = verify_roundtrip(&frames, &decoded, 768.0).unwrap();
                assert!(err < 0.25, "{} px error {err}", method.name());
                if method.uses_retained() {
                    assert_eq!(decoded[0].geometry_hints.len(), 2);
                }
            }
        }
    }
}
