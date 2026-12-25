//! Celestial renderer for Clock's Night Sky event: subtle atmospheric glow,
//! multi-tier twinkling starfield, three undulating Aurora Borealis curtains
//! with vertical shimmer rays, and tapered shooting stars / bolide fireballs.
//!
//! Drawn on `BACKGROUND_LAYER` right after Christmas string lights (when
//! active) so every foreground layer — digits, floor, garden, visitors,
//! wooden frame, and corner lamps — sits crisply in front of the sky, and
//! every sky primitive is clipped strictly inside the interior cabinet bounds.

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
            ARRIVE_TICKS, ActiveMeteor, MeteorKind, NightSkyEvent, Star, StarTier, StarTint,
            WakeEmber, sky_bounds, sky_point, smooth_band,
        },
    },
    presentation::Bounds,
};

/// Horizontal subdivision per aurora curtain ribbon.
const AURORA_SEGMENTS: usize = 22;

struct RibbonSpec {
    nx_min: f32,
    nx_max: f32,
    base_ny: f32,
    height_ny: f32,
    amp1: f32,
    freq1: f32,
    speed1: f32,
    amp2: f32,
    freq2: f32,
    speed2: f32,
    phase_idx: usize,
    bottom_color: RenderColor,
    mid_color: RenderColor,
    top_color: RenderColor,
    bottom_alpha: f32,
    mid_alpha: f32,
    top_alpha: f32,
    draw_rays: bool,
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
            BACKGROUND_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(center.x, center.y),
                radius,
                color,
            )),
        );
    } else {
        disc(frame, BACKGROUND_LAYER, center, radius, bounds, color);
    }
}

/// Draws a delicate 4-point diffraction cross glint centered at `center`.
fn draw_cross_glint(
    frame: &mut RenderFrame,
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

    // Horizontal spike
    polygon(
        frame,
        BACKGROUND_LAYER,
        vec![
            rot(-length, 0.0),
            rot(0.0, half_width),
            rot(length, 0.0),
            rot(0.0, -half_width),
        ],
        bounds,
        color,
    );
    // Vertical spike
    polygon(
        frame,
        BACKGROUND_LAYER,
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

pub(super) fn render(frame: &mut RenderFrame, event: &NightSkyEvent, layout: Layout) {
    let star_vis = event.star_visibility();
    let aurora_vis = event.aurora_visibility();
    if star_vis <= 0.001
        && aurora_vis <= 0.001
        && event.meteors.is_empty()
        && event.embers.is_empty()
    {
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
    for ember in &event.embers {
        render_ember(frame, *ember, bounds, unit);
    }
    for meteor in &event.meteors {
        render_meteor(frame, *meteor, bounds, unit);
    }
}

/// Subtle luminous zenith and horizon airglow bands inside the cabinet wall.
/// Keeps alpha gentle so Christmas string lights and live digits stay crisp.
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
            clipped_circle(frame, pos, r, bounds, faded(rgb, alpha));
        }
        StarTier::Mid => {
            let alpha = (0.50 + 0.44 * wave) * vis;
            clipped_circle(frame, pos, r * 2.35, bounds, faded(rgb, 0.13 * alpha));
            clipped_circle(frame, pos, r, bounds, faded(rgb, alpha));
        }
        StarTier::Jewel => {
            let sparkle = wave * wave;
            let alpha = (0.68 + 0.32 * wave) * vis;
            clipped_circle(
                frame,
                pos,
                r * (2.8 + 0.6 * sparkle),
                bounds,
                faded(rgb, (0.14 + 0.08 * sparkle) * vis),
            );
            let spike_len = r * (2.6 + 1.45 * sparkle);
            let spike_w = (r * 0.36).max(0.65 * unit);
            draw_cross_glint(
                frame,
                pos,
                spike_len,
                spike_w,
                0.0,
                bounds,
                faded(rgb, (0.48 + 0.36 * sparkle) * vis),
            );
            clipped_circle(
                frame,
                pos,
                r * 0.92,
                bounds,
                faded(RenderColor::rgb(1.0, 0.99, 0.98), alpha),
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
    // Slow solar-wind color breathing between emerald-cyan-violet and brief
    // aquamarine-rose gusts over the 26.5 s Presenting window.
    let gust = 0.5 + 0.5 * libm::sinf(time_s * 0.24 + event.hue_bias * TAU);

    let emerald = RenderColor::rgb(0.16, 0.95, 0.62);
    let electric_cyan = RenderColor::rgb(0.14, 0.84, 0.98);
    let sea_teal = RenderColor::rgb(0.10, 0.66, 0.72);
    let royal_violet = RenderColor::rgb(0.50, 0.28, 0.96);
    let soft_rose = RenderColor::rgb(0.86, 0.30, 0.70);
    let mint_white = RenderColor::rgb(0.54, 1.0, 0.84);

    let wisp_shift = 0.07 * libm::sinf(time_s * 0.19 + event.aurora_phase[2]);

    let ribbons = [
        // Back wide atmospheric veil (violet -> magenta crown)
        RibbonSpec {
            nx_min: 0.0,
            nx_max: 1.0,
            base_ny: 0.61,
            height_ny: 0.36,
            amp1: 0.052,
            freq1: 4.4,
            speed1: 0.32,
            amp2: 0.026,
            freq2: 9.2,
            speed2: 0.52,
            phase_idx: 0,
            bottom_color: mix_color(sea_teal, electric_cyan, gust * 0.55),
            mid_color: mix_color(royal_violet, soft_rose, gust * 0.45),
            top_color: mix_color(royal_violet, soft_rose, 0.35 + gust * 0.45),
            bottom_alpha: 0.14,
            mid_alpha: 0.11,
            top_alpha: 0.048,
            draw_rays: false,
        },
        // Hero sweeping emerald-cyan curtain with silky vertical light pleats
        RibbonSpec {
            nx_min: 0.02,
            nx_max: 0.98,
            base_ny: 0.52,
            height_ny: 0.34,
            amp1: 0.064,
            freq1: 5.2,
            speed1: 0.44,
            amp2: 0.030,
            freq2: 11.0,
            speed2: 0.70,
            phase_idx: 1,
            bottom_color: mix_color(emerald, electric_cyan, gust * 0.38),
            mid_color: mix_color(sea_teal, royal_violet, 0.32 + gust * 0.30),
            top_color: mix_color(royal_violet, soft_rose, 0.25 + gust * 0.50),
            bottom_alpha: 0.28,
            mid_alpha: 0.15,
            top_alpha: 0.055,
            draw_rays: true,
        },
        // Foreground dancing aquamarine ribbon
        RibbonSpec {
            nx_min: (0.09 + wisp_shift).clamp(0.02, 0.25),
            nx_max: (0.91 + wisp_shift).clamp(0.75, 0.98),
            base_ny: 0.59,
            height_ny: 0.24,
            amp1: 0.044,
            freq1: 6.6,
            speed1: 0.58,
            amp2: 0.022,
            freq2: 13.5,
            speed2: 0.88,
            phase_idx: 2,
            bottom_color: mix_color(mint_white, electric_cyan, 0.42),
            mid_color: mix_color(emerald, electric_cyan, 0.55),
            top_color: royal_violet,
            bottom_alpha: 0.21,
            mid_alpha: 0.10,
            top_alpha: 0.035,
            draw_rays: false,
        },
    ];

    for spec in &ribbons {
        render_ribbon(frame, event, bounds, time_s, aurora_vis, spec);
    }
}

fn render_ribbon(
    frame: &mut RenderFrame,
    event: &NightSkyEvent,
    bounds: Bounds,
    time_s: f32,
    aurora_vis: f32,
    spec: &RibbonSpec,
) {
    let p0 = event.aurora_phase[spec.phase_idx];
    let p1 = event.aurora_phase[(spec.phase_idx + 1) % 4];
    let p2 = event.aurora_phase[(spec.phase_idx + 2) % 4];

    let sample = |i: usize| -> (f32, f32, f32, f32) {
        let u = i as f32 / AURORA_SEGMENTS as f32;
        let nx = spec.nx_min + (spec.nx_max - spec.nx_min) * u;
        let wave = spec.amp1 * libm::sinf(u * spec.freq1 + time_s * spec.speed1 + p0)
            + spec.amp2 * libm::sinf(u * spec.freq2 - time_s * spec.speed2 + p1);
        let y_bot = (spec.base_ny + wave).clamp(0.18, 0.88);
        let h_mod = 0.74 + 0.26 * libm::sinf(u * 4.8 + time_s * 0.55 + p2);
        let h = spec.height_ny * h_mod * (0.55 + 0.45 * aurora_vis);
        let edge = smooth_band(0.0, 0.16, u) * smooth_band(1.0, 0.84, u);
        let fold = 0.62
            + 0.38
                * (0.5 + 0.5 * libm::sinf(u * 13.5 - time_s * 1.15 + p1))
                * (0.5 + 0.5 * libm::cosf(u * 7.0 + time_s * 0.72 + p2));
        (nx, y_bot, h, edge * fold * aurora_vis)
    };

    // Five smooth vertical gradient bands feather both the lower ionization
    // lip and the ghostly upper crown so no hard horizontal seam shows.
    const BANDS: [(f32, f32, f32, f32); 5] = [
        (-0.06, 0.04, 0.0, 0.34), // soft feather below lower ionization arc
        (0.04, 0.20, 0.0, 1.00),  // bright luminous ionization core
        (0.20, 0.44, 0.45, 0.72), // rich emerald-teal transition
        (0.44, 0.72, 0.80, 0.42), // translucent teal-violet body
        (0.72, 1.00, 1.00, 0.20), // wispy upper veil
    ];

    let mut prev = sample(0);
    for i in 1..=AURORA_SEGMENTS {
        let cur = sample(i);
        let env = (prev.3 + cur.3) * 0.5;
        if env > 0.01 {
            for (f0, f1, color_t, weight) in BANDS {
                let rgb = if color_t <= 0.5 {
                    mix_color(spec.bottom_color, spec.mid_color, color_t * 2.0)
                } else {
                    mix_color(spec.mid_color, spec.top_color, (color_t - 0.5) * 2.0)
                };
                let base_a = if color_t <= 0.5 {
                    spec.bottom_alpha + (spec.mid_alpha - spec.bottom_alpha) * (color_t * 2.0)
                } else {
                    spec.mid_alpha + (spec.top_alpha - spec.mid_alpha) * ((color_t - 0.5) * 2.0)
                };
                let alpha = (base_a * weight * env).clamp(0.0, 0.36);
                if alpha <= 0.004 {
                    continue;
                }
                let bl = sky_point(
                    bounds,
                    Vec2::new(prev.0, (prev.1 + prev.2 * f0).clamp(0.04, 1.0)),
                );
                let br = sky_point(
                    bounds,
                    Vec2::new(cur.0, (cur.1 + cur.2 * f0).clamp(0.04, 1.0)),
                );
                let tr = sky_point(
                    bounds,
                    Vec2::new(cur.0, (cur.1 + cur.2 * f1).clamp(0.04, 1.0)),
                );
                let tl = sky_point(
                    bounds,
                    Vec2::new(prev.0, (prev.1 + prev.2 * f1).clamp(0.04, 1.0)),
                );
                polygon(
                    frame,
                    BACKGROUND_LAYER,
                    vec![bl, br, tr, tl],
                    bounds,
                    faded(rgb, alpha),
                );
            }

            // Soft vertical curtain light-shafts (two-tier feathered quads) on
            // the hero ribbon instead of hard triangular spikes.
            if spec.draw_rays {
                let u_mid = (i as f32 - 0.5) / AURORA_SEGMENTS as f32;
                let shimmer = 0.5 + 0.5 * libm::sinf(u_mid * 19.0 - time_s * 1.35 + p0);
                if shimmer > 0.50 {
                    let ray_strength = ((shimmer - 0.50) / 0.50) * env;
                    let nx_mid = (prev.0 + cur.0) * 0.5;
                    let half_w = (cur.0 - prev.0) * 0.36;
                    let y_bot = (prev.1 + cur.1) * 0.5 + 0.01;
                    let h = (prev.2 + cur.2) * 0.5 * (0.55 + 0.38 * shimmer);
                    let y_mid = (y_bot + h * 0.48).min(1.0);
                    let y_top = (y_bot + h).min(1.0);
                    // Lower luminous shaft
                    polygon(
                        frame,
                        BACKGROUND_LAYER,
                        vec![
                            sky_point(bounds, Vec2::new(nx_mid - half_w, y_bot)),
                            sky_point(bounds, Vec2::new(nx_mid + half_w, y_bot)),
                            sky_point(bounds, Vec2::new(nx_mid + half_w * 0.85, y_mid)),
                            sky_point(bounds, Vec2::new(nx_mid - half_w * 0.85, y_mid)),
                        ],
                        bounds,
                        faded(spec.bottom_color, (0.12 * ray_strength).clamp(0.0, 0.18)),
                    );
                    // Upper ghostly feather
                    polygon(
                        frame,
                        BACKGROUND_LAYER,
                        vec![
                            sky_point(bounds, Vec2::new(nx_mid - half_w * 0.85, y_mid)),
                            sky_point(bounds, Vec2::new(nx_mid + half_w * 0.85, y_mid)),
                            sky_point(bounds, Vec2::new(nx_mid + half_w * 0.45, y_top)),
                            sky_point(bounds, Vec2::new(nx_mid - half_w * 0.45, y_top)),
                        ],
                        bounds,
                        faded(spec.mid_color, (0.06 * ray_strength).clamp(0.0, 0.10)),
                    );
                }
            }
        }
        prev = cur;
    }
}

fn meteor_palette(kind: MeteorKind) -> (RenderColor, RenderColor, RenderColor) {
    // `(core_white, inner_trail, outer_glow)`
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
    // Tail trails behind along the exact flight vector and shrinks as the head
    // finishes burning up.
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

    // Outer luminous plasma wake (tapered triangle/quad from head to tail).
    let outer_half = head_r * (1.85 + 0.75 * flare);
    polygon(
        frame,
        BACKGROUND_LAYER,
        vec![head + perp * outer_half, head - perp * outer_half, tail],
        bounds,
        faded(glow_rgb, (0.28 * alpha).clamp(0.0, 0.48)),
    );

    // Crisp hot inner trail (76% of full tail length).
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

    // Soft glowing head halo + white-hot core.
    clipped_circle(
        frame,
        head,
        head_r * (2.8 + 1.8 * flare),
        bounds,
        faded(glow_rgb, (0.24 + 0.18 * flare) * base_alpha),
    );
    clipped_circle(frame, head, head_r, bounds, faded(core_rgb, alpha));

    // Incandescent diffraction cross flash for bolides (especially during flare).
    if bolide && (base_alpha > 0.25 || flare > 0.1) {
        let glint_len = head_r * (3.2 + 3.4 * flare);
        let glint_w = (head_r * 0.34).max(0.75 * unit);
        draw_cross_glint(
            frame,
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

fn render_ember(frame: &mut RenderFrame, ember: WakeEmber, bounds: Bounds, unit: f32) {
    let t = f32::from(ember.age) / f32::from(ember.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let (core_rgb, inner_rgb, glow_rgb) = meteor_palette(ember.kind);
    let twinkle = if (ember.age.wrapping_add(ember.seed)) % 7 < 3 {
        1.15
    } else {
        0.52
    };
    let fade = (1.0 - t) * (1.0 - t * 0.35);
    let alpha = (fade * twinkle).clamp(0.0, 1.0);
    let r = ember.radius_units * unit * (0.45 + 0.55 * (1.0 - t));
    let rgb = mix_color(core_rgb, inner_rgb, (t * 1.4).clamp(0.0, 1.0));
    clipped_circle(
        frame,
        ember.pos,
        r * 2.2,
        bounds,
        faded(glow_rgb, alpha * 0.24),
    );
    clipped_circle(frame, ember.pos, r, bounds, faded(rgb, alpha));
}
