//! Celestial renderer for Clock's Night Sky event, split across two depths:
//! - `render_sky` on `BACKGROUND_LAYER` (after Christmas string lights): subtle
//!   atmospheric glow, 56-star twinkling starfield, two layered vertical
//!   Aurora Borealis curtains (5-band hero + 4-band background) with
//!   magnetic-zenith drapery rays, and distant shooting stars / bolide
//!   fireballs.
//! - `render_room` on `SHOT_LAYER` (in front of the live digits, outside
//!   `FACE_LAYERS`): subtle aurora reflection sheen on lit digit tops, soft
//!   bolide/impact celestial blooms, struck-digit impact shimmers, real
//!   rotating molten meteorites, and room-plane sparks bouncing off the digits
//!   and wooden floor.
//!
//! Every primitive on both layers is strictly clipped inside the interior
//! cabinet sky rectangle.

use std::f32::consts::TAU;

use engine_core::Vec2;

use super::{
    tanks::{disc, faded, polygon},
    *,
};
use crate::{
    events::{
        FIXED_HZ,
        night_sky::{
            ARRIVE_TICKS, ActiveMeteor, CelestialFlash, DigitShimmer, METEORITE_DISSOLVE_TICKS,
            MeteorKind, Meteorite, NightSkyEvent, Star, StarTier, StarTint, WakeEmber, sky_bounds,
            sky_point, smooth_band,
        },
    },
    presentation::Bounds,
};

/// Horizontal subdivision for the continuous misty aurora under-veils.
const BACK_VEIL_SEGMENTS: usize = 24;
const HERO_VEIL_SEGMENTS: usize = 28;
/// Closely-spaced vertical magnetic-field-aligned rays giving true polar
/// drapery texture instead of flat horizontal ribbons.
const HERO_RAY_COUNT: usize = 46;
const BACK_RAY_COUNT: usize = 22;

struct CurtainSample {
    nx: f32,
    y_bot: f32,
    height: f32,
    density: f32,
    /// Subtle perspective tilt toward the magnetic zenith above the frame.
    tilt_x: f32,
}

fn mix_color(a: RenderColor, b: RenderColor, t: f32) -> RenderColor {
    let u = t.clamp(0.0, 1.0);
    RenderColor::rgba(
        a.r + (b.r - a.r) * u,
        a.g + (b.g - a.g) * u,
        a.b + (b.b - a.b) * u,
        a.a + (b.a - a.a) * u,
    )
}

/// Draws a circle using a fast `RenderCircle` when fully inside `bounds`, or a
/// Sutherland-Hodgman clipped polygon when straddling a frame edge.
fn clipped_circle(
    frame: &mut RenderFrame,
    layer: i32,
    center: Vec2,
    radius: f32,
    bounds: Bounds,
    color: RenderColor,
) {
    if radius <= 1e-4 || color.a <= 0.003 {
        return;
    }
    if center.x + radius < bounds.min.x
        || center.x - radius > bounds.max.x
        || center.y + radius < bounds.min.y
        || center.y - radius > bounds.max.y
    {
        return;
    }
    if center.x - radius >= bounds.min.x
        && center.x + radius <= bounds.max.x
        && center.y - radius >= bounds.min.y
        && center.y + radius <= bounds.max.y
    {
        frame.push_primitive(
            layer,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(center.x, center.y),
                radius,
                color,
            )),
        );
    } else {
        disc(frame, layer, center, radius, bounds, color);
    }
}

/// Draws a delicate 4-point diffraction cross glint centered at `center`.
fn draw_cross_glint(
    frame: &mut RenderFrame,
    layer: i32,
    center: Vec2,
    length: f32,
    half_width: f32,
    angle: f32,
    bounds: Bounds,
    color: RenderColor,
) {
    if length <= 1e-3 || half_width <= 1e-4 || color.a <= 0.004 {
        return;
    }
    let c = libm::cosf(angle);
    let s = libm::sinf(angle);
    let rot = |x: f32, y: f32| Vec2::new(center.x + x * c - y * s, center.y + x * s + y * c);

    polygon(
        frame,
        layer,
        vec![
            rot(-length, 0.0),
            rot(0.0, half_width),
            rot(length, 0.0),
            rot(0.0, -half_width),
        ],
        bounds,
        color,
    );
    polygon(
        frame,
        layer,
        vec![
            rot(0.0, -length),
            rot(half_width, 0.0),
            rot(0.0, length),
            rot(-half_width, 0.0),
        ],
        bounds,
        color,
    );
}

/// Renders the distant midnight sky behind the digits and frame.
pub(super) fn render_sky(frame: &mut RenderFrame, event: &NightSkyEvent, layout: Layout) {
    let star_vis = event.star_visibility();
    let aurora_vis = event.aurora_visibility();
    if star_vis <= 0.001 && aurora_vis <= 0.001 && event.meteors.is_empty() {
        return;
    }

    let bounds = sky_bounds(layout);
    let time_s = event.tick as f32 / FIXED_HZ as f32;
    let unit = layout.room_unit();

    render_sky_glow(frame, bounds, star_vis, aurora_vis);
    if star_vis > 0.003 {
        render_stars(frame, event, bounds, time_s, unit, star_vis);
    }
    if aurora_vis > 0.003 {
        render_aurora(frame, event, bounds, time_s, aurora_vis);
    }
    for meteor in &event.meteors {
        render_meteor(frame, *meteor, bounds, unit);
    }
}

/// Renders room-plane interactions on `SHOT_LAYER` (in front of the live digits):
/// aurora reflections along lit digit tops, soft celestial blooms, struck-digit
/// shimmers, real tumbling molten meteorites, and bouncing sparks.
pub(super) fn render_room(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &NightSkyEvent,
    layout: Layout,
) {
    let aurora_vis = event.aurora_visibility();
    if aurora_vis <= 0.003
        && event.embers.is_empty()
        && event.meteorites.is_empty()
        && event.digit_shimmers.is_empty()
        && event.flashes.is_empty()
    {
        return;
    }

    let bounds = sky_bounds(layout);
    let time_s = event.tick as f32 / FIXED_HZ as f32;
    let unit = layout.room_unit();

    if aurora_vis > 0.005 {
        render_digit_aurora_sheen(frame, state, event, layout, bounds, time_s, aurora_vis);
    }
    for flash in &event.flashes {
        render_celestial_flash(frame, *flash, bounds);
    }
    for shimmer in &event.digit_shimmers {
        render_digit_shimmer(frame, *shimmer, bounds);
    }
    for ember in &event.embers {
        render_ember(frame, *ember, bounds, unit);
    }
    for meteorite in &event.meteorites {
        render_meteorite(frame, meteorite, bounds, unit);
    }
}

/// Subtle luminous zenith and horizon airglow bands inside the cabinet wall.
fn render_sky_glow(frame: &mut RenderFrame, bounds: Bounds, star_vis: f32, aurora_vis: f32) {
    let bands = [
        (
            0.00_f32,
            0.22_f32,
            RenderColor::rgba(0.07, 0.09, 0.24, 0.14 * star_vis),
        ),
        (
            0.52,
            0.78,
            RenderColor::rgba(0.03, 0.15, 0.22, 0.10 * aurora_vis),
        ),
        (
            0.74,
            1.00,
            RenderColor::rgba(0.08, 0.06, 0.26, 0.15 * aurora_vis),
        ),
    ];
    for (y0, y1, color) in bands {
        if color.a <= 0.003 {
            continue;
        }
        let p0 = sky_point(bounds, Vec2::new(0.0, y0));
        let p1 = sky_point(bounds, Vec2::new(1.0, y1));
        polygon(
            frame,
            BACKGROUND_LAYER,
            vec![
                Vec2::new(p0.x, p0.y),
                Vec2::new(p1.x, p0.y),
                Vec2::new(p1.x, p1.y),
                Vec2::new(p0.x, p1.y),
            ],
            bounds,
            color,
        );
    }
}

fn star_rgb(tint: StarTint) -> RenderColor {
    match tint {
        StarTint::Diamond => RenderColor::rgb(0.95, 0.97, 1.0),
        StarTint::IceCyan => RenderColor::rgb(0.76, 0.93, 1.0),
        StarTint::Sapphire => RenderColor::rgb(0.66, 0.80, 1.0),
        StarTint::Champagne => RenderColor::rgb(1.0, 0.93, 0.78),
        StarTint::PaleRose => RenderColor::rgb(1.0, 0.84, 0.92),
    }
}

fn render_stars(
    frame: &mut RenderFrame,
    event: &NightSkyEvent,
    bounds: Bounds,
    time_s: f32,
    unit: f32,
    star_vis: f32,
) {
    let arrive_frac = (event.tick as f32 / ARRIVE_TICKS as f32).clamp(0.0, 1.0);
    for star in &event.stars {
        render_star(frame, *star, bounds, time_s, unit, star_vis, arrive_frac);
    }
}

fn render_star(
    frame: &mut RenderFrame,
    star: Star,
    bounds: Bounds,
    time_s: f32,
    unit: f32,
    star_vis: f32,
    arrive_frac: f32,
) {
    let staggered = smooth_band(
        star.arrive_delay,
        (star.arrive_delay + 0.42).min(1.0),
        arrive_frac,
    );
    let vis = star_vis * staggered;
    if vis <= 0.005 {
        return;
    }

    let pos = sky_point(bounds, Vec2::new(star.nx, star.ny));
    let wave = 0.5 + 0.5 * libm::sinf(time_s * star.twinkle_speed + star.twinkle_phase);
    let rgb = star_rgb(star.tint);
    let r = star.size * unit;

    match star.tier {
        StarTier::Dust => {
            let alpha = (0.28 + 0.36 * wave) * vis;
            clipped_circle(frame, BACKGROUND_LAYER, pos, r, bounds, faded(rgb, alpha));
        }
        StarTier::Mid => {
            let alpha = (0.50 + 0.44 * wave) * vis;
            clipped_circle(
                frame,
                BACKGROUND_LAYER,
                pos,
                r * 2.35,
                bounds,
                faded(rgb, 0.13 * alpha),
            );
            clipped_circle(frame, BACKGROUND_LAYER, pos, r, bounds, faded(rgb, alpha));
        }
        StarTier::Jewel => {
            let sparkle = wave * wave;
            let alpha = (0.68 + 0.32 * wave) * vis;
            clipped_circle(
                frame,
                BACKGROUND_LAYER,
                pos,
                r * (2.8 + 0.6 * sparkle),
                bounds,
                faded(rgb, (0.14 + 0.08 * sparkle) * vis),
            );
            let spike_len = r * (2.6 + 1.45 * sparkle);
            let spike_w = (r * 0.36).max(0.65 * unit);
            draw_cross_glint(
                frame,
                BACKGROUND_LAYER,
                pos,
                spike_len,
                spike_w,
                0.0,
                bounds,
                faded(rgb, (0.48 + 0.36 * sparkle) * vis),
            );
            clipped_circle(
                frame,
                BACKGROUND_LAYER,
                pos,
                r * 0.92,
                bounds,
                faded(RenderColor::rgb(1.0, 0.99, 0.98), alpha),
            );
        }
    }
}

/// Evaluates the local Aurora Borealis shimmer color & intensity at normalized
/// horizontal position `nx` so the live digits can catch reflections of the
/// wave currently passing behind them.
fn aurora_reflection_at(event: &NightSkyEvent, nx: f32, time_s: f32) -> (RenderColor, f32) {
    let gust = 0.5 + 0.5 * libm::sinf(time_s * 0.24 + event.hue_bias * TAU);
    let emerald = RenderColor::rgb(0.24, 1.0, 0.72);
    let electric_cyan = RenderColor::rgb(0.22, 0.90, 1.0);
    let soft_violet = RenderColor::rgb(0.68, 0.46, 1.0);

    let p0 = event.aurora_phase[1];
    let p1 = event.aurora_phase[2];
    let fold = 0.5 + 0.5 * libm::sinf(nx * 13.5 - time_s * 1.15 + p1);
    let crest = 0.5 + 0.5 * libm::sinf(nx * 5.2 + time_s * 0.44 + p0);
    let c1 = mix_color(emerald, electric_cyan, gust * 0.55 + crest * 0.30);
    let color = mix_color(c1, soft_violet, (1.0 - fold) * 0.32 * gust);
    let intensity = 0.45 + 0.55 * fold * (0.65 + 0.35 * crest);
    (color, intensity)
}

/// Subtle shifting emerald-cyan-violet aurora sheen kissing the upper rims of
/// anchored lit digit blocks.
fn render_digit_aurora_sheen(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &NightSkyEvent,
    layout: Layout,
    bounds: Bounds,
    time_s: f32,
    aurora_vis: f32,
) {
    let face = state.face_layout(layout);
    let half = face.pitch * crate::digit_surfaces::CELL_HALF;
    let strip_h = half * 0.36;
    let sky_w = (bounds.max.x - bounds.min.x).max(1.0);
    let sky_h = (bounds.max.y - bounds.min.y).max(1.0);

    for segment in state.segments() {
        if !segment.lit || segment.representation != SegmentRepresentation::Anchored {
            continue;
        }
        for cell in segment.cells() {
            let center = face.cell_center(segment.id, cell);
            let nx = ((center.x - bounds.min.x) / sky_w).clamp(0.0, 1.0);
            let ny = ((center.y - bounds.min.y) / sky_h).clamp(0.0, 1.0);
            // Upper digit cells catch more northern-lights reflection than the
            // lower row.
            let height_weight = (0.35 + 0.65 * smooth_band(0.20, 0.72, ny)).clamp(0.0, 1.0);
            let (rgb, wave_i) = aurora_reflection_at(event, nx, time_s);
            let alpha = (0.24 * aurora_vis * height_weight * wave_i).clamp(0.0, 0.30);
            if alpha <= 0.01 {
                continue;
            }
            let top = center.y + half;
            let bot = top - strip_h;
            polygon(
                frame,
                SHOT_LAYER,
                vec![
                    Vec2::new(center.x - half * 0.92, bot),
                    Vec2::new(center.x + half * 0.92, bot),
                    Vec2::new(center.x + half * 0.96, top),
                    Vec2::new(center.x - half * 0.96, top),
                ],
                bounds,
                faded(rgb, alpha),
            );
        }
    }
}

fn render_aurora(
    frame: &mut RenderFrame,
    event: &NightSkyEvent,
    bounds: Bounds,
    time_s: f32,
    aurora_vis: f32,
) {
    // Slow solar-wind hue breathing between classic arctic emerald-cyan-violet
    // and brief aquamarine-rose-magenta substorms.
    let gust = 0.5 + 0.5 * libm::sinf(time_s * 0.24 + event.hue_bias * TAU);

    let emerald_hem = RenderColor::rgb(0.20, 1.0, 0.58);
    let mint_core = RenderColor::rgb(0.36, 1.0, 0.78);
    let electric_cyan = RenderColor::rgb(0.12, 0.84, 0.96);
    let arctic_teal = RenderColor::rgb(0.08, 0.58, 0.72);
    let royal_violet = RenderColor::rgb(0.46, 0.24, 0.94);
    let rose_magenta = RenderColor::rgb(0.84, 0.26, 0.66);

    let p0 = event.aurora_phase[0];
    let p1 = event.aurora_phase[1];
    let p2 = event.aurora_phase[2];
    let p3 = event.aurora_phase[3];

    // 1. Distant high-altitude violet/teal curtain arching across the upper sky.
    let back_sample = |u: f32| -> CurtainSample {
        // Gentle 3D S-fold bunching increases optical density along curtain curves.
        let fold = 0.042 * libm::sinf(u * 5.2 + time_s * 0.22 + p0);
        let nx = (0.01 + 0.98 * u + fold).clamp(0.01, 0.99);
        let dfold = 0.042 * 5.2 * libm::cosf(u * 5.2 + time_s * 0.22 + p0);
        let fold_boost = (0.85 / (0.98 + dfold).max(0.42)).clamp(0.60, 1.55);

        let arch = 0.06 * libm::sinf(u * std::f32::consts::PI);
        let wave = 0.048 * libm::sinf(u * 4.2 + time_s * 0.26 + p0)
            + 0.024 * libm::sinf(u * 9.5 - time_s * 0.42 + p1);
        let y_bot = (0.48 + arch + wave).clamp(0.30, 0.76);
        let h_var = 0.78 + 0.22 * libm::sinf(u * 6.4 - time_s * 0.38 + p2);
        // Tall upper veil reaching smoothly up toward the canopy so no hard
        // horizontal top edge forms.
        let height = (0.56 * h_var * (0.65 + 0.35 * aurora_vis)).min(1.02 - y_bot);
        let edge = smooth_band(0.0, 0.16, u) * smooth_band(1.0, 0.84, u);
        let opening = 0.35 + 0.65 * (0.5 + 0.5 * libm::sinf(u * 7.8 + time_s * 0.34 + p3));
        CurtainSample {
            nx,
            y_bot,
            height,
            density: (edge * opening * fold_boost * aurora_vis).clamp(0.0, 1.35),
            tilt_x: (nx - 0.5) * 0.08,
        }
    };

    let back_bottom = mix_color(arctic_teal, electric_cyan, 0.35 + gust * 0.35);
    let back_mid = mix_color(royal_violet, arctic_teal, 0.32);
    let back_top = mix_color(royal_violet, rose_magenta, 0.38 + gust * 0.42);
    render_curtain_veil(
        frame,
        bounds,
        BACK_VEIL_SEGMENTS,
        &back_sample,
        [
            (-0.04, 0.06, back_bottom, 0.032),
            (0.06, 0.26, back_bottom, 0.085),
            (0.26, 0.58, back_mid, 0.072),
            (0.58, 1.00, back_top, 0.034),
        ],
    );
    render_curtain_rays(
        frame,
        bounds,
        BACK_RAY_COUNT,
        &back_sample,
        time_s,
        p2,
        p3,
        back_bottom,
        back_mid,
        back_top,
        0.52,
    );

    // 2. Foreground Hero Aurora Curtain: dramatic sweeping emerald-cyan lower
    //    ionization hem with tall, closely-packed dancing vertical light pillars
    //    fading seamlessly upward into violet and rose-magenta mist.
    let hero_sample = |u: f32| -> CurtainSample {
        // S-curve drapery folds create bright edge-on luminous crests and
        // quieter starlit windows between folds.
        let fold = 0.058 * libm::sinf(u * 6.4 - time_s * 0.28 + p1)
            + 0.022 * libm::sinf(u * 13.0 + time_s * 0.44 + p2);
        let nx = (0.02 + 0.96 * u + fold).clamp(0.015, 0.985);
        let dfold = 0.058 * 6.4 * libm::cosf(u * 6.4 - time_s * 0.28 + p1)
            + 0.022 * 13.0 * libm::cosf(u * 13.0 + time_s * 0.44 + p2);
        let fold_boost = (0.90 / (0.96 + dfold).max(0.36)).clamp(0.52, 1.85);

        // Sweeping diagonal drape: gently lower on one side, soaring higher on
        // the other, with organic scalloped folds along the bottom hem.
        let slope = (u - 0.48) * 0.14 * libm::cosf(time_s * 0.14 + p0);
        let drape = 0.075 * libm::sinf(u * 4.8 + time_s * 0.34 + p1)
            + 0.034 * libm::sinf(u * 10.6 - time_s * 0.56 + p2)
            + 0.015 * libm::sinf(u * 18.5 + time_s * 0.85 + p3);
        let y_bot = (0.43 + slope + drape).clamp(0.24, 0.72);
        let h_var = 0.72 + 0.28 * libm::sinf(u * 5.6 + time_s * 0.42 + p0);
        let height = (0.64 * h_var * (0.60 + 0.40 * aurora_vis)).min(1.04 - y_bot);
        let edge = smooth_band(0.0, 0.14, u) * smooth_band(1.0, 0.86, u);
        let breathe = 0.38
            + 0.62
                * (0.5 + 0.5 * libm::sinf(u * 9.2 - time_s * 0.72 + p2))
                * (0.6 + 0.4 * libm::cosf(u * 4.5 + time_s * 0.45 + p0));
        CurtainSample {
            nx,
            y_bot,
            height,
            density: (edge * breathe * fold_boost * aurora_vis).clamp(0.0, 1.55),
            tilt_x: (nx - 0.5) * 0.11,
        }
    };

    let hero_hem = mix_color(emerald_hem, mint_core, 0.30 + gust * 0.25);
    let hero_lower = mix_color(emerald_hem, electric_cyan, 0.28 + gust * 0.34);
    let hero_mid = mix_color(arctic_teal, royal_violet, 0.34 + gust * 0.28);
    let hero_upper = mix_color(royal_violet, rose_magenta, 0.25 + gust * 0.52);

    render_curtain_veil(
        frame,
        bounds,
        HERO_VEIL_SEGMENTS,
        &hero_sample,
        [
            (-0.045, 0.035, hero_hem, 0.048),
            (0.035, 0.16, hero_lower, 0.125),
            (0.16, 0.42, hero_mid, 0.088),
            (0.42, 0.74, hero_upper, 0.044),
            (0.74, 1.00, hero_upper, 0.016),
        ],
    );
    render_curtain_rays(
        frame,
        bounds,
        HERO_RAY_COUNT,
        &hero_sample,
        time_s,
        p0,
        p1,
        hero_hem,
        hero_lower,
        hero_upper,
        1.0,
    );
}

/// Renders the continuous misty atmospheric under-veil of a polar curtain,
/// tilted subtly along magnetic field lines and tapering softly to near-zero
/// high in the sky so there is never a hard ribbon-like top boundary.
fn render_curtain_veil<const N: usize>(
    frame: &mut RenderFrame,
    bounds: Bounds,
    segments: usize,
    sample: &impl Fn(f32) -> CurtainSample,
    bands: [(f32, f32, RenderColor, f32); N],
) {
    let mut prev = sample(0.0);
    for i in 1..=segments {
        let cur = sample(i as f32 / segments as f32);
        let env = (prev.density + cur.density) * 0.5;
        if env > 0.015 {
            for (f0, f1, rgb, base_a) in bands {
                let alpha = (base_a * env).clamp(0.0, 0.26);
                if alpha <= 0.004 {
                    continue;
                }
                let pt = |s: &CurtainSample, f: f32| {
                    let y = (s.y_bot + s.height * f).clamp(0.04, 1.0);
                    let x = (s.nx - s.tilt_x * (y - s.y_bot)).clamp(0.0, 1.0);
                    sky_point(bounds, Vec2::new(x, y))
                };
                polygon(
                    frame,
                    BACKGROUND_LAYER,
                    vec![pt(&prev, f0), pt(&cur, f0), pt(&cur, f1), pt(&prev, f1)],
                    bounds,
                    faded(rgb, alpha),
                );
            }
        }
        prev = cur;
    }
}

/// Renders densely spaced, independently dancing vertical aurora rays/pillars
/// aligned toward the magnetic zenith above the cabinet. Rapid sideways
/// traveling shimmer waves create the signature "piano-key" rippling drapery
/// and feathery uneven upper crown of a real Aurora Borealis.
#[allow(clippy::too_many_arguments)]
fn render_curtain_rays(
    frame: &mut RenderFrame,
    bounds: Bounds,
    ray_count: usize,
    sample: &impl Fn(f32) -> CurtainSample,
    time_s: f32,
    phase_a: f32,
    phase_b: f32,
    hem_color: RenderColor,
    mid_color: RenderColor,
    top_color: RenderColor,
    gain: f32,
) {
    let spacing = 1.0 / ray_count as f32;
    for i in 0..ray_count {
        let u = (i as f32 + 0.5) * spacing;
        let s = sample(u);
        if s.density <= 0.03 {
            continue;
        }

        // Fast-traveling ripple waves along the curtain make individual
        // vertical pillars brighten, stretch skyward, and fade organically.
        let ripple1 = 0.5 + 0.5 * libm::sinf(u * 34.0 - time_s * 1.95 + phase_a);
        let ripple2 = 0.5 + 0.5 * libm::sinf(u * 59.0 + time_s * 1.25 + phase_b);
        let ripple3 = 0.5 + 0.5 * libm::cosf(u * 17.5 - time_s * 0.85 + phase_a * 1.7);
        let ray_energy =
            (0.22 + 0.78 * ripple1 * (0.45 + 0.55 * ripple2)) * (0.55 + 0.45 * ripple3);
        let strength = s.density * ray_energy * gain;
        if strength <= 0.05 {
            continue;
        }

        // Strongly varied per-ray vertical reach produces the natural feathery,
        // flame-like upper crown of polar light pillars instead of a flat top.
        let reach = (0.42 + 0.76 * ripple1 * (0.55 + 0.45 * ripple3)).clamp(0.35, 1.18);
        let ray_h = (s.height * reach).min(1.0 - s.y_bot);
        if ray_h <= 0.04 {
            continue;
        }

        let half_w = spacing * (0.62 + 0.48 * ripple2);
        let x_at = |y: f32| (s.nx - s.tilt_x * (y - s.y_bot)).clamp(0.0, 1.0);

        let y0 = (s.y_bot - 0.015).max(0.06);
        let y1 = (s.y_bot + ray_h * 0.16).min(1.0);
        let y2 = (s.y_bot + ray_h * 0.52).min(1.0);
        let y3 = (s.y_bot + ray_h).min(1.0);

        let quad = |ya: f32, yb: f32, wa: f32, wb: f32| {
            let xa = x_at(ya);
            let xb = x_at(yb);
            vec![
                sky_point(bounds, Vec2::new((xa - wa).max(0.0), ya)),
                sky_point(bounds, Vec2::new((xa + wa).min(1.0), ya)),
                sky_point(bounds, Vec2::new((xb + wb).min(1.0), yb)),
                sky_point(bounds, Vec2::new((xb - wb).max(0.0), yb)),
            ]
        };

        // 1. Luminous lower ionization hem (brightest, crispest part of the ray).
        let a_hem = (0.22 * strength).clamp(0.0, 0.30);
        if a_hem > 0.005 {
            polygon(
                frame,
                BACKGROUND_LAYER,
                quad(y0, y1, half_w * 0.72, half_w * 0.96),
                bounds,
                faded(hem_color, a_hem),
            );
        }
        // 2. Tall glowing emerald-cyan vertical light column.
        let a_mid = (0.14 * strength).clamp(0.0, 0.20);
        if a_mid > 0.005 {
            polygon(
                frame,
                BACKGROUND_LAYER,
                quad(y1, y2, half_w * 0.96, half_w * 0.84),
                bounds,
                faded(mid_color, a_mid),
            );
        }
        // 3. Ethereal feathered violet/rose upper spire dissolving into space.
        let a_top = (0.068 * strength).clamp(0.0, 0.11);
        if a_top > 0.004 {
            polygon(
                frame,
                BACKGROUND_LAYER,
                quad(y2, y3, half_w * 0.84, half_w * 0.28),
                bounds,
                faded(top_color, a_top),
            );
        }
    }
}

fn meteor_palette(kind: MeteorKind) -> (RenderColor, RenderColor, RenderColor) {
    match kind {
        MeteorKind::SilverCyan => (
            RenderColor::rgb(0.96, 0.99, 1.0),
            RenderColor::rgb(0.62, 0.92, 1.0),
            RenderColor::rgb(0.32, 0.72, 1.0),
        ),
        MeteorKind::WarmGold => (
            RenderColor::rgb(1.0, 0.98, 0.90),
            RenderColor::rgb(1.0, 0.84, 0.46),
            RenderColor::rgb(1.0, 0.62, 0.24),
        ),
        MeteorKind::BolideEmerald => (
            RenderColor::rgb(0.94, 1.0, 0.97),
            RenderColor::rgb(0.36, 1.0, 0.78),
            RenderColor::rgb(0.16, 0.86, 0.96),
        ),
        MeteorKind::BolideChampagne => (
            RenderColor::rgb(1.0, 0.99, 0.92),
            RenderColor::rgb(1.0, 0.86, 0.48),
            RenderColor::rgb(1.0, 0.56, 0.28),
        ),
    }
}

fn render_meteor(frame: &mut RenderFrame, meteor: ActiveMeteor, bounds: Bounds, unit: f32) {
    let (base_alpha, flare) = meteor.intensity();
    let alpha = (base_alpha + 0.35 * flare).clamp(0.0, 1.0);
    if alpha <= 0.008 {
        return;
    }

    let t = meteor.progress();
    let head = sky_point(bounds, meteor.normalized_pos(t));
    let tail_t = (t - meteor.tail_fraction * (0.45 + 0.55 * base_alpha)).max(0.0);
    let tail = sky_point(bounds, meteor.normalized_pos(tail_t));
    let span = head - tail;
    let span_len = libm::sqrtf(span.x * span.x + span.y * span.y);
    if span_len <= 1e-3 {
        return;
    }
    let dir = span / span_len;
    let perp = Vec2::new(-dir.y, dir.x);
    let (core_rgb, inner_rgb, glow_rgb) = meteor_palette(meteor.kind);
    let bolide = meteor.kind.is_bolide();

    let head_r = if bolide {
        (3.4 + 2.4 * flare) * unit
    } else {
        2.1 * unit
    };

    let outer_half = head_r * (1.85 + 0.75 * flare);
    polygon(
        frame,
        BACKGROUND_LAYER,
        vec![head + perp * outer_half, head - perp * outer_half, tail],
        bounds,
        faded(glow_rgb, (0.28 * alpha).clamp(0.0, 0.48)),
    );

    let inner_tail = head - dir * (span_len * 0.76);
    let inner_half = head_r * 0.78;
    polygon(
        frame,
        BACKGROUND_LAYER,
        vec![
            head + perp * inner_half,
            head - perp * inner_half,
            inner_tail,
        ],
        bounds,
        faded(inner_rgb, (0.82 * alpha).clamp(0.0, 0.96)),
    );

    clipped_circle(
        frame,
        BACKGROUND_LAYER,
        head,
        head_r * (2.8 + 1.8 * flare),
        bounds,
        faded(glow_rgb, (0.24 + 0.18 * flare) * base_alpha),
    );
    clipped_circle(
        frame,
        BACKGROUND_LAYER,
        head,
        head_r,
        bounds,
        faded(core_rgb, alpha),
    );

    if bolide && (base_alpha > 0.25 || flare > 0.1) {
        let glint_len = head_r * (3.2 + 3.4 * flare);
        let glint_w = (head_r * 0.34).max(0.75 * unit);
        draw_cross_glint(
            frame,
            BACKGROUND_LAYER,
            head,
            glint_len,
            glint_w,
            std::f32::consts::FRAC_PI_4,
            bounds,
            faded(
                core_rgb,
                ((0.55 + 0.45 * flare) * base_alpha).clamp(0.0, 1.0),
            ),
        );
    }
}

fn render_celestial_flash(frame: &mut RenderFrame, flash: CelestialFlash, bounds: Bounds) {
    let t = f32::from(flash.age) / f32::from(flash.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let fade = (1.0 - t) * (1.0 - t) * flash.strength;
    let (_, inner_rgb, glow_rgb) = meteor_palette(flash.kind);
    let tint = mix_color(inner_rgb, glow_rgb, 0.45);
    for (scale, base_a) in [(1.0_f32, 0.025), (0.68, 0.042), (0.40, 0.068)] {
        let r = flash.radius * scale * (0.70 + 0.40 * t);
        clipped_circle(
            frame,
            SHOT_LAYER,
            flash.origin,
            r,
            bounds,
            faded(tint, (base_a * fade).clamp(0.0, 0.14)),
        );
    }
}

fn render_digit_shimmer(frame: &mut RenderFrame, shimmer: DigitShimmer, bounds: Bounds) {
    let t = f32::from(shimmer.age) / f32::from(shimmer.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let fade = (1.0 - t) * (1.0 - t) * shimmer.intensity;
    let (core_rgb, inner_rgb, glow_rgb) = meteor_palette(shimmer.kind);
    let c = shimmer.center;
    let h = shimmer.half;

    // Soft outer stardust halo around the struck digit block.
    clipped_circle(
        frame,
        SHOT_LAYER,
        c,
        h * (1.85 + 0.45 * t),
        bounds,
        faded(glow_rgb, (0.26 * fade).clamp(0.0, 0.34)),
    );
    // Crisp luminous face flash over the exact struck block.
    let pad = h * (1.04 + 0.08 * (1.0 - t));
    polygon(
        frame,
        SHOT_LAYER,
        vec![
            Vec2::new(c.x - pad, c.y - pad),
            Vec2::new(c.x + pad, c.y - pad),
            Vec2::new(c.x + pad, c.y + pad),
            Vec2::new(c.x - pad, c.y + pad),
        ],
        bounds,
        faded(
            mix_color(core_rgb, inner_rgb, t),
            (0.42 * fade).clamp(0.0, 0.55),
        ),
    );
}

fn render_meteorite(frame: &mut RenderFrame, m: &Meteorite, bounds: Bounds, unit: f32) {
    let t = f32::from(m.age) / f32::from(m.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let dissolve_start = 1.0 - f32::from(METEORITE_DISSOLVE_TICKS) / f32::from(m.life.max(1));
    let alpha = if t > dissolve_start {
        (1.0 - smooth_band(dissolve_start, 1.0, t)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if alpha <= 0.01 {
        return;
    }

    // Heat cools smoothly from 1.0 (white-hot molten) down to ~0.18 (dark crust
    // with faint glowing volcanic fissures).
    let heat = (1.0 - t * 1.15).clamp(0.14, 1.0);
    let (core_rgb, inner_rgb, glow_rgb) = meteor_palette(m.kind);
    let crust_rgb = RenderColor::rgb(0.24, 0.22, 0.25);

    // 1. Short glowing velocity comet tail while streaking or bouncing fast.
    let speed = m.vel.length();
    if speed > 3.5 && m.trail.len() >= 2 {
        let tail_pt = m.trail[0];
        let span = m.pos - tail_pt;
        let len = span.length();
        if len > 0.25 {
            let dir = span / len;
            let perp = Vec2::new(-dir.y, dir.x);
            let tail_alpha = ((speed / 26.0).clamp(0.0, 1.0) * heat * alpha).clamp(0.0, 1.0);
            polygon(
                frame,
                SHOT_LAYER,
                vec![
                    m.pos + perp * (m.radius * 0.95),
                    m.pos - perp * (m.radius * 0.95),
                    tail_pt,
                ],
                bounds,
                faded(glow_rgb, 0.34 * tail_alpha),
            );
            let inner_tail = m.pos - dir * (len * 0.65);
            polygon(
                frame,
                SHOT_LAYER,
                vec![
                    m.pos + perp * (m.radius * 0.45),
                    m.pos - perp * (m.radius * 0.45),
                    inner_tail,
                ],
                bounds,
                faded(inner_rgb, 0.72 * tail_alpha),
            );
        }
    }

    // 2. Radiant outer thermal halo (strongest when molten hot).
    clipped_circle(
        frame,
        SHOT_LAYER,
        m.pos,
        m.radius * (2.3 + 0.9 * heat),
        bounds,
        faded(glow_rgb, (0.28 * heat * alpha).clamp(0.0, 0.36)),
    );

    // 3. Irregular 7-facet rotating stony-iron meteorite silhouette.
    let facets = 7usize;
    let body_color = mix_color(crust_rgb, inner_rgb, (heat * 0.85).clamp(0.0, 1.0));
    let mut rock_pts = Vec::with_capacity(facets);
    for i in 0..facets {
        let a = m.angle + i as f32 * TAU / facets as f32;
        let wobble = 0.82 + 0.26 * (((m.seed >> (i * 5)) & 0x1F) as f32 / 31.0);
        let r = m.radius * wobble * (0.78 + 0.22 * alpha);
        rock_pts.push(m.pos + Vec2::new(libm::cosf(a) * r, libm::sinf(a) * r));
    }
    polygon(
        frame,
        SHOT_LAYER,
        rock_pts,
        bounds,
        faded(body_color, alpha),
    );

    // 4. Molten inner core / glowing fissure veins that dim as the rock cools.
    let core_color = mix_color(inner_rgb, core_rgb, heat);
    let mut core_pts = Vec::with_capacity(5);
    for i in 0..5 {
        let a = m.angle + 0.4 + i as f32 * TAU / 5.0;
        let r = m.radius * (0.34 + 0.26 * heat) * alpha;
        core_pts.push(m.pos + Vec2::new(libm::cosf(a) * r, libm::sinf(a) * r));
    }
    polygon(
        frame,
        SHOT_LAYER,
        core_pts,
        bounds,
        faded(core_color, (0.92 * heat * alpha).clamp(0.0, 1.0)),
    );

    // Subtle crisp sparkle while freshly fallen and molten.
    if heat > 0.62 {
        let flare_a = ((heat - 0.62) / 0.38 * alpha).clamp(0.0, 1.0);
        draw_cross_glint(
            frame,
            SHOT_LAYER,
            m.pos,
            m.radius * (1.8 + 0.9 * flare_a),
            (m.radius * 0.20).max(0.7 * unit),
            m.angle * 0.5,
            bounds,
            faded(core_rgb, 0.55 * flare_a),
        );
    }
}

fn render_ember(frame: &mut RenderFrame, ember: WakeEmber, bounds: Bounds, unit: f32) {
    let t = f32::from(ember.age) / f32::from(ember.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let (core_rgb, inner_rgb, glow_rgb) = meteor_palette(ember.kind);
    let twinkle = if (ember.age.wrapping_add(ember.seed)) % 7 < 3 {
        1.15
    } else {
        0.58
    };
    let fade = (1.0 - t) * (1.0 - t * 0.30);
    let alpha = (fade * twinkle).clamp(0.0, 1.0);
    let r = ember.radius_units * unit * (0.45 + 0.55 * (1.0 - t));
    let rgb = mix_color(core_rgb, inner_rgb, (t * 1.35).clamp(0.0, 1.0));

    // Draw a crisp motion streak for fast-moving / bouncing room sparks.
    if !ember.rising {
        let delta = ember.pos - ember.prev_pos;
        let speed_step = delta.length();
        if speed_step > 0.08 {
            let dir = delta / speed_step;
            let perp = Vec2::new(-dir.y, dir.x);
            let tail = ember.pos - delta * 3.8;
            polygon(
                frame,
                SHOT_LAYER,
                vec![
                    ember.pos + perp * (r * 0.85),
                    ember.pos - perp * (r * 0.85),
                    tail,
                ],
                bounds,
                faded(inner_rgb, (alpha * 0.72).clamp(0.0, 0.92)),
            );
        }
    }

    clipped_circle(
        frame,
        SHOT_LAYER,
        ember.pos,
        r * 2.3,
        bounds,
        faded(glow_rgb, alpha * 0.26),
    );
    clipped_circle(frame, SHOT_LAYER, ember.pos, r, bounds, faded(rgb, alpha));
}
