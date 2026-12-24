//! Native two-seat view of the local orbital siege trial.
use super::*;
use engine_common::{Camera2, RenderColor, RenderPoint, RenderPrimitive, RenderText, TextAnchor};
use engine_core::Vec2;
use scenario_spacewars::{
    SpacewarsAction, SpacewarsScenario,
    siege::{
        Bank, Bed, ChainTrial, CleaveTrial, Escape, Excavation, Floor, Flow, Hill, Recovery,
        Rescue, SecondStrike, Siege, Site, SlideTrial, Slope, TransferTrial,
    },
};

const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    controls_help: concat!(
        "Orbital Siege / P1 ship and P2 tank. R restarts.\n",
        "Ship   A/D steer, W thrust, S brake, X reverse, K cannon, Space laser, J wings.\n",
        "Tank   Num 4/6 drive, release to brake. Hold PageDown to aim with 4/6 and set power with 8/5. Home fires.\n",
        "Material trials   Space cuts rock. T switches tank weapon. E toggles direct drive in traction, soil and shock trials.\n",
        "Tunnel cutter   Up/down aims the tunnel cutter. Hold Z to cut.\n",
        "Pads   Ship uses standard controls. Tank drives with left stick, aims with right stick and fires with X."
    ),
    ..TERRAIN_REGISTRATION
};

const DRIVE: u32 = u32::from_le_bytes(*b"DRIV");
const TOOL: u32 = u32::from_le_bytes(*b"CUTR");
const BORE: u32 = u32::from_le_bytes(*b"BORE");
pub(super) struct Trial(Siege, Controls);

#[derive(Default)]
struct Controls {
    tool_held: bool,
    drive_held: bool,
    opening: Option<Opening>,
}

#[derive(Clone, Copy)]
enum Opening {
    Second(SecondStrike),
    Chain(ChainTrial),
    Escape(u64),
}

impl Opening {
    fn start(self, seed: u64) -> Siege {
        match self {
            Self::Second(run) => run.start(seed),
            Self::Chain(run) => run.start(seed),
            Self::Escape(_) => Escape::Park.start(seed),
        }
    }

    fn trigger(self) -> u64 {
        match self {
            Self::Second(run) => run.trigger(),
            Self::Chain(_) => ChainTrial::TRIGGER,
            Self::Escape(tick) => tick,
        }
    }

    fn step(self, game: &mut Siege) {
        match self {
            Self::Second(run) => run.step(game),
            Self::Chain(run) => run.step(game),
            Self::Escape(_) => Escape::Park.step(game),
        }
    }
}

impl Trial {
    fn overhang(&self) -> bool {
        matches!(self.0.site, Site::Shock(Hill::Rockslide(Slope::Overhang)))
    }

    fn refuge(&self) -> f32 {
        if self.0.span().is_some() {
            CleaveTrial::REFUGE_X
        } else if self.0.bearings().is_some() {
            TransferTrial::REFUGE_X
        } else {
            Rescue::REFUGE_X
        }
    }

    pub(super) fn from_env(seed: u64) -> Option<Self> {
        let lab = std::env::var("SPACEWARS_ORBITAL_SIEGE").ok()?;
        let opening = match lab.as_str() {
            "escape" => Some(Opening::Escape(Escape::SHOT)),
            "escape-edge" => Some(Opening::Escape(168)),
            "escape-late" => Some(Opening::Escape(301)),
            "chain-reaction" => Some(Opening::Chain(ChainTrial::RUNS[0][1])),
            "chain-reaction-offset" => Some(Opening::Chain(ChainTrial::RUNS[1][1])),
            "chain-reaction-single" => Some(Opening::Chain(ChainTrial::RUNS[2][1])),
            "second-strike" => Some(Opening::Second(SecondStrike::RUNS[0][1])),
            "second-strike-early" => Some(Opening::Second(SecondStrike::RUNS[1][1])),
            "second-strike-repeat" => Some(Opening::Second(SecondStrike::RUNS[2][1])),
            _ => None,
        };
        if let Some(run) = opening {
            return Some(Self(
                run.start(seed),
                Controls {
                    opening,
                    ..Default::default()
                },
            ));
        }
        let site = match lab.as_str() {
            "landslide" => Site::Shock(Hill::Rockslide(Slope::Bank(Bank::Deep))),
            "landslide-thin" => Site::Shock(Hill::Rockslide(Slope::Bank(Bank::Shallow))),
            "landslide-empty" => Site::Shock(Hill::Rockslide(Slope::Bank(Bank::Empty))),
            "rockslide" => Site::Shock(Hill::Rockslide(Slope::Steps)),
            "rockslide-bare" => Site::Shock(Hill::Rockslide(Slope::Bare)),
            "rockslide-catch" => Site::Shock(Hill::Rockslide(Slope::Catch)),
            "shatter" | "shatter-high" => Site::Shock(Hill::Fault {
                high: lab == "shatter-high",
            }),
            "fault" => Site::Shock(Hill::Fault { high: false }),
            "fault-high" => Site::Shock(Hill::Fault { high: true }),
            "cleave" => Site::Shock(Hill::Cleave { heavy: true }),
            "cleave-light" => Site::Shock(Hill::Cleave { heavy: false }),
            "transfer" => Site::Shock(Hill::Transfer { short: false }),
            "transfer-short" => Site::Shock(Hill::Transfer { short: true }),
            "shear" => Site::Shock(Hill::Shear { short: false }),
            "shear-short" => Site::Shock(Hill::Shear { short: true }),
            "excavation" => Site::Shock(Hill::Gate),
            "rescue" => Rescue::Timing.site(),
            "rescue-press" => Rescue::Press.site(),
            "divide" => Site::Shock(Hill::Keystone(Floor::Divide)),
            "rupture" => Site::Shock(Hill::Keystone(Floor::Rupture)),
            "quarry" => Site::Shock(Hill::Keystone(Floor::Quarry)),
            "keystone" | "keystone-undercut" => Site::Shock(Hill::Keystone(Floor::Undercut)),
            "keystone-notched" => Site::Shock(Hill::Keystone(Floor::Notched)),
            "keystone-pier" => Site::Shock(Hill::Keystone(Floor::Pier)),
            "keystone-severed" => Site::Shock(Hill::Keystone(Floor::Severed)),
            "keystone-vault" => Site::Shock(Hill::Keystone(Floor::Vault)),
            "keystone-flat" => Site::Shock(Hill::Keystone(Floor::Thin)),
            "flexure" | "flexure-thin" => Site::Shock(Hill::Flexure(Floor::Thin)),
            "flexure-solid" => Site::Shock(Hill::Flexure(Floor::Solid)),
            "flexure-layered" => Site::Shock(Hill::Flexure(Floor::Layered)),
            "flexure-thick" => Site::Shock(Hill::Flexure(Floor::Thick)),
            "creep-solid" => Site::Shock(Hill::Creep(Floor::Solid)),
            "creep-thin" => Site::Shock(Hill::Creep(Floor::Thin)),
            "creep" | "creep-layered" => Site::Shock(Hill::Creep(Floor::Layered)),
            "creep-thick" => Site::Shock(Hill::Creep(Floor::Thick)),
            "pinch" => Site::Shock(Hill::Pinch(Floor::Thin)),
            "pinch-solid" => Site::Shock(Hill::Pinch(Floor::Solid)),
            "pinch-layered" => Site::Shock(Hill::Pinch(Floor::Layered)),
            "pinch-thick" => Site::Shock(Hill::Pinch(Floor::Thick)),
            "cascade" => Site::Shock(Hill::Cascade(Floor::Solid)),
            "cascade-thin" => Site::Shock(Hill::Cascade(Floor::Thin)),
            "cascade-layered" => Site::Shock(Hill::Cascade(Floor::Layered)),
            "cascade-thick" => Site::Shock(Hill::Cascade(Floor::Thick)),
            "collision" => Site::Shock(Hill::Collision(Floor::Solid)),
            "collision-thin" => Site::Shock(Hill::Collision(Floor::Thin)),
            "collision-layered" => Site::Shock(Hill::Collision(Floor::Layered)),
            "collision-thick" => Site::Shock(Hill::Collision(Floor::Thick)),
            "breakthrough" => Site::Shock(Hill::Shaft(Floor::Thin)),
            "breakthrough-fixed" => Site::Shock(Hill::Shaft(Floor::Fixed)),
            "breakthrough-solid" => Site::Shock(Hill::Shaft(Floor::Solid)),
            "breakthrough-layered" => Site::Shock(Hill::Shaft(Floor::Layered)),
            "breakthrough-thick" => Site::Shock(Hill::Shaft(Floor::Thick)),
            "aftershock" => Site::Shock(Hill::Overhang),
            "aftershock-west" => Site::Shock(Hill::WestPier),
            "aftershock-east" => Site::Shock(Hill::EastPier),
            "shock" => Site::Shock(Hill::Bank),
            "shock-bluff" => Site::Shock(Hill::Bluff),
            "shock-slot" => Site::Shock(Hill::Slot),
            "shock-solid" => Site::Shock(Hill::Solid),
            "shock-layer" => Site::Shock(Hill::Layered),
            "soil-flat" => Site::Soil(Bed::Flat),
            "soil" => Site::Soil(Bed::Step),
            "soil-bank" => Site::Soil(Bed::Bank),
            "traction" => {
                return Some(Self(
                    Siege::recovery(seed, Recovery::Exit, true),
                    Controls::default(),
                ));
            }
            "traction-cap" => {
                return Some(Self(
                    Siege::recovery(seed, Recovery::Cap, true),
                    Controls::default(),
                ));
            }
            "crag" => Site::Crag,
            "pass" => Site::Pass,
            "spire" => Site::Spire,
            "ridge" => Site::Ridge,
            "rift" => Site::Rift,
            "seam" => Site::Seam,
            "pillar" => Site::Pillar,
            "gallery" => Site::Gallery,
            "lintel" => Site::Lintel,
            "vault" => Site::Vault,
            "deck" => Site::Deck,
            "arch" => Site::Arch,
            "causeway" => Site::Causeway,
            "crown" => Site::Crown,
            "scree" => Site::Scree,
            "slide" => Site::Slide,
            "caprock" => Site::Caprock,
            "press" => Site::Press,
            "burial" => Site::Burial,
            "overload" => Site::Overload,
            "reversal" => Site::Reversal,
            "shelf" => Site::Shelf,
            "crossing" => Site::Crossing,
            "wide-pier" => Site::WidePier,
            "narrow-pier" => Site::NarrowPier,
            _ => return None,
        };
        let mut game = Siege::new(seed, site);
        if matches!(lab.as_str(), "shatter" | "shatter-high") {
            game.enable_shatter();
        }
        Some(Self(game, Controls::default()))
    }

    fn view(&self, center: Vec2, height: f32, label: String) -> RenderFrame {
        let camera = Camera2::new(RenderPoint::new(center.x, center.y), height);
        let mut frame = self.0.frame(camera);
        if let Some(tool) = self.0.tunnel_cutter() {
            use engine_common::{Fill, RenderCircle, RenderLine, Stroke};
            let p = self.0.world.planets[0];
            let point = |at: Vec2| {
                let v = p.position + at.rotate_radians(p.wrapper_angle);
                RenderPoint::new(v.x, v.y)
            };
            if let Some(report) = self.0.fault() {
                let mut mark = |face: scenario_spacewars::siege::FaultFace, color, width| {
                    let half = Vec2::new(-face.normal.y, face.normal.x) * 0.24;
                    frame.push_primitive(
                        18,
                        RenderPrimitive::Line(RenderLine::new(
                            point(face.at - half),
                            point(face.at + half),
                            Stroke::new(color, width),
                        )),
                    );
                };
                if report.peak.price > 0. {
                    mark(report.peak, RenderColor::rgb(1., 0.75, 0.2), 2.);
                }
                for c in &report.cracks {
                    if self.0.tick() - c.tick < 60 {
                        mark(c.face, RenderColor::rgb(1., 0.34, 0.22), 3.);
                    }
                }
                if let Some(b) = self.0.shatter().and_then(|s| s.strongest.as_ref())
                    && self.0.tick() - b.tick < 40
                {
                    for c in &b.breaks {
                        let mut face = c.face;
                        face.at = b.origin + face.at.rotate_radians(b.angle);
                        face.normal = face.normal.rotate_radians(b.angle);
                        mark(face, RenderColor::rgb(1., 0.62, 0.16), 3.);
                    }
                }
            }
            if let Some(r) = self.0.runout() {
                let mint = RenderColor::rgb(0.4, 1., 0.85);
                if self.overhang() {
                    if let Some(c) = self.0.clearance() {
                        let color = if c.gap() > 0. {
                            mint
                        } else {
                            RenderColor::rgb(1., 0.64, 0.4)
                        };
                        for (a, b) in [
                            ((c.edge, 33.8), (c.rear, 33.8)),
                            ((c.edge, 33.8), (c.edge, 34.25)),
                            ((c.rear, 33.8), (c.rear, 34.25)),
                        ] {
                            frame.push_primitive(
                                18,
                                RenderPrimitive::Line(RenderLine::new(
                                    point(Vec2::new(a.0, a.1)),
                                    point(Vec2::new(b.0, b.1)),
                                    Stroke::new(color, 2.),
                                )),
                            );
                        }
                    }
                } else {
                    frame.push_primitive(
                        18,
                        RenderPrimitive::Line(RenderLine::new(
                            point(Vec2::new(SlideTrial::LINE, 34.25)),
                            point(Vec2::new(SlideTrial::LINE, 36.75)),
                            Stroke::new(mint, 2.),
                        )),
                    );
                }
                if let Some(flow) = &self.0.flow {
                    let cyan = RenderColor::rgb(0.32, 0.88, 1.);
                    frame.push_primitive(
                        18,
                        RenderPrimitive::Line(RenderLine::new(
                            point(Vec2::new(Flow::GAUGE, 34.25)),
                            point(Vec2::new(Flow::GAUGE, 37.75)),
                            Stroke::new(cyan, 1.5),
                        )),
                    );
                    for &cell in &flow.packed {
                        let color = if flow.reformed.contains(&cell) {
                            RenderColor::rgb(0.42, 1., 0.46)
                        } else {
                            cyan
                        };
                        frame.push_primitive(
                            19,
                            RenderPrimitive::Circle(RenderCircle {
                                center: point(cell),
                                radius: 0.12,
                                fill: Some(Fill::new(color)),
                                stroke: None,
                            }),
                        );
                    }
                }
                for f in self.0.world.terrain_fragments() {
                    let Some(m) = self.0.world.terrain_fragment_motion(f.id) else {
                        continue;
                    };
                    let tint = match r.depth(f.id.value()) {
                        0 => RenderColor::rgb(1., 0.73, 0.34),
                        1 => RenderColor::rgb(0.35, 0.89, 1.),
                        _ => RenderColor::rgb(1., 0.45, 0.68),
                    };
                    frame.push_primitive(
                        19,
                        RenderPrimitive::Circle(RenderCircle {
                            center: RenderPoint::new(m.position.x, m.position.y),
                            radius: 0.13,
                            fill: Some(Fill::new(tint)),
                            stroke: None,
                        }),
                    );
                }
            }
            if self.0.site.rescue() {
                frame.push_primitive(
                    18,
                    RenderPrimitive::Line(RenderLine::new(
                        point(Vec2::new(self.refuge(), 16.75)),
                        point(Vec2::new(self.refuge(), 18.75)),
                        Stroke::new(RenderColor::rgb(0.4, 1., 0.85), 2.),
                    )),
                );
            }
            let mount = point(tool.mount);
            let (color, width) = if tool.gun.beam.is_some() {
                (RenderColor::rgb(1., 0.41, 0.28), 2.8)
            } else {
                (RenderColor::rgb(0.4, 1., 0.85), 1.)
            };
            frame.push_primitive(
                18,
                RenderPrimitive::Line(RenderLine::new(
                    mount,
                    point(tool.sight),
                    Stroke::new(color, width),
                )),
            );
            frame.push_primitive(
                19,
                RenderPrimitive::Circle(RenderCircle {
                    center: mount,
                    radius: 0.18,
                    fill: Some(Fill::new(color)),
                    stroke: None,
                }),
            );
        }
        frame.push_primitive(
            20,
            RenderPrimitive::Text(RenderText {
                position: RenderPoint::new(center.x, center.y + 0.44 * height),
                text: label,
                size: 16.,
                color: RenderColor::WHITE,
                anchor: TextAnchor::Center,
            }),
        );
        frame
    }
}

impl ClientScenario for Trial {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }
    fn tick_model(&self) -> TickModel {
        SpacewarsScenario::tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if dt.is_zero() {
            return StepResult { terminated: false };
        }
        if let Some(run) = self.1.opening {
            if self.0.tick() + 1 < run.trigger() {
                run.step(&mut self.0);
                return StepResult { terminated: false };
            }
            if actions.is_empty() {
                return StepResult { terminated: false };
            }
            self.1.opening = None;
        }
        if self.0.elapsed() == 0 && actions.is_empty() {
            return StepResult { terminated: false };
        }
        let switch = actions
            .iter()
            .any(|a| matches!(a, Action::Scenario { kind: TOOL, .. }));
        if switch && !self.1.tool_held {
            self.0.toggle_cutter();
        }
        self.1.tool_held = switch;
        let drive = actions
            .iter()
            .any(|a| matches!(a, Action::Scenario { kind: DRIVE, .. }));
        if drive
            && !self.1.drive_held
            && let Some(meter) = &self.0.traction
        {
            self.0.set_direct_drive(!meter.direct);
        }
        self.1.drive_held = drive;
        let control = actions
            .iter()
            .find_map(SurfaceTankAction::decode)
            .filter(|(seat, _)| *seat == PlayerId::PLAYER_2)
            .map_or(
                SurfaceTankAction {
                    brake: true,
                    ..Default::default()
                },
                |(_, a)| a,
            );
        if let Some([angle, fire]) = actions.iter().find_map(|a| match a {
            Action::Scenario {
                kind: BORE,
                payload,
            } => Some(payload.as_slice()),
            _ => None,
        }) {
            self.0.aim_tunnel(*angle, *fire != 0);
        }
        self.0.step_actions(actions, control)
    }
    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        let mut actions = input.actions_for_spacewars(&self.0.world, false, [false; 2]);
        actions.retain(|a| SpacewarsAction::decode(a).is_some_and(|s| s.player() == 0));
        if self.0.lasers().is_some() && input.is_pressed(crate::input::GameKey::TerrainTool) {
            actions.push(Action::scenario(TOOL, vec![]));
        }
        if self.0.traction.is_some() && input.is_pressed(crate::input::GameKey::TerrainDrill) {
            actions.push(Action::scenario(DRIVE, vec![]));
        }
        if let Some(tool) = self.0.tunnel_cutter() {
            use crate::input::GameKey;
            let delta = i8::from(input.is_pressed(GameKey::NesUp))
                - i8::from(input.is_pressed(GameKey::NesDown));
            let fire = input.is_pressed(GameKey::NesA);
            if delta != 0 || fire {
                actions.push(Action::scenario(
                    BORE,
                    vec![tool.degrees.saturating_add_signed(delta), fire.into()],
                ));
            }
        }
        let mut tank =
            input.surface_tank_input(1, input.surface_pilot_input(1, SurfaceKeys::InTank));
        // Save the opening until either player acts. The ship otherwise
        // passes the cut while the players are still finding their controls.
        if (self.0.elapsed() == 0 || self.1.opening.is_some())
            && actions.is_empty()
            && !tank.fire
            && tank.drive == 0.
            && tank.aim == 0.
            && tank.power == 0.
        {
            return actions;
        }
        tank.brake |= tank.drive == 0.;
        actions.push(tank.encode(PlayerId::PLAYER_2));
        actions
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        let w = &self.0.world;
        let ship = &w.ships[0];
        let p = w.planets[0];
        let aspect = (viewport.aspect_ratio() * 0.5).max(0.1);
        let offset = ship.position - p.position;
        let center = p.position + offset * 0.35;
        let overview = ((offset.x.abs() + 77.) / aspect).max(offset.y.abs() + 77.) * 1.25;
        let (near, height) = if matches!(
            self.0.site,
            Site::Shock(
                Hill::Shaft(_)
                    | Hill::Collision(_)
                    | Hill::Cascade(_)
                    | Hill::Pinch(_)
                    | Hill::Creep(_)
                    | Hill::Flexure(_)
                    | Hill::Keystone(_)
            )
        ) {
            (29., 36f32.max(28. / aspect))
        } else if self.0.wave().is_some() {
            (37.5, 18f32.max(26. / aspect))
        } else if self.0.soil.is_some() {
            (35., 12f32.max(15. / aspect))
        } else if self.0.pressure.is_some() {
            (39., 21f32.max(27. / aspect))
        } else if Site::DIG.contains(&self.0.site) {
            (39., 25f32.max(26. / aspect))
        } else if self.0.shelf().is_some() {
            (40., 30f32.max(29. / aspect))
        } else {
            (42., 53f32.max(40. / aspect))
        };
        let base = p.position + Vec2::new(0., near).rotate_radians(p.wrapper_angle);
        let mut focus = base;
        let mut status = if let Some(t) = w.tank_snapshot(self.0.tank) {
            let delta = t.assembly.chassis.position - base;
            if self.0.soil.is_some() {
                focus += delta;
            } else if delta.length() > 10. {
                focus += delta.normalized() * (delta.length() - 10.);
            }
            let elevation = t.command.elevation.to_degrees();
            let pan = if t.command.facing > 0. {
                elevation
            } else {
                180. - elevation
            };
            format!(
                "P2   Armor {:.0}   Frame {:.0}%   {:.0}°   {:.0} m/s",
                t.health,
                100. * t.frame_integrity,
                pan,
                t.command.power
            )
        } else {
            "P2   Tank lost     R to restart".into()
        };
        if let Some(m) = &self.0.pressure {
            if let Some((_, scenario_spacewars::tanks::TankDamageCause::Crush)) = m.loss {
                status = format!(
                    "P2   Frame crushed   Armor left {:.0}    R to restart",
                    m.armor
                );
            } else if m.loss.is_none() {
                status = format!(
                    "P2   Armor {:.0}   Frame {:.0}%   Roof {:.1} MN",
                    m.armor,
                    100. * m.frame,
                    m.load.map_or(0., |l| l.roof_kn / 1000.)
                );
            }
        }
        let mut pilot = if self.0.elapsed() == 0 {
            format!("{:?}   K to fire   /   Move to start", self.0.site)
        } else {
            format!(
                "{:?}    P1   Ship {:.0}    {:.1} s",
                self.0.site,
                ship.life,
                self.0.elapsed() as f32 / 60.
            )
        };
        if let Some([p1, p2]) = self.0.lasers() {
            pilot = format!(
                "P1   Ship {:.0}   Cutter {:.1} kJ   Dust {}",
                ship.life,
                p1.charge_kj,
                self.0.dust().packets
            );
            if let Some(m) = &self.0.pressure {
                pilot = format!(
                    "P1   Ship {:.0}   Peak {:.1} MN   Frame work {:.0} kJ",
                    ship.life,
                    m.peak_kn / 1000.,
                    m.steady_kj + m.impact_kj
                );
            } else if Site::DIG.contains(&self.0.site) {
                let (count, span, lost) = self
                    .0
                    .shelves()
                    .fold((0, 0., 0.), |(count, span, lost), s| {
                        (count + 1, span + s.length, lost + s.released_tonnes)
                    });
                pilot = format!(
                    "P1   Ship {:.0}   {:.1} kJ    Ledges {count}    Span {span:.1} m    Freed {lost:.2} t",
                    ship.life, p1.charge_kj
                );
            } else if let Some(span) = self.0.shelf().filter(|s| s.bridge) {
                let left = span.joints.first().unwrap().integrity;
                let right = span.joints.last().unwrap().integrity;
                pilot = format!(
                    "P1   Ship {:.0}   Banks {:.0}% / {:.0}%   Freed {:.2} t",
                    ship.life,
                    left * 100.,
                    right * 100.,
                    span.released_tonnes
                );
            } else if let Some(shelf) = self.0.shelf() {
                let broken = shelf.joints.iter().filter(|j| j.broken.is_some()).count();
                let gauge = if broken > 0 { "Sag at break" } else { "Sag" };
                pilot = format!(
                    "P1   Ship {:.0}   {:.1} kJ    {gauge} {:.1} cm    Root {:.0}%    Breaks {broken}",
                    ship.life,
                    p1.charge_kj,
                    shelf.sag * 100.,
                    shelf.joints[0].integrity * 100.
                );
            }
            if w.tank_snapshot(self.0.tank).is_some() {
                if let Some(r) = self.0.rockfall() {
                    let gun = if r.clod {
                        "Clod"
                    } else if r.buried > 0. {
                        "Rock"
                    } else {
                        "Clear"
                    };
                    let wheels = r.wheels.iter().filter(|&&w| w).count();
                    status = format!(
                        "P2   Frame {:.0}%   Gun {gun}   Wheels in rubble {wheels}/2",
                        100. * self.0.pressure.as_ref().unwrap().frame
                    );
                }
                if let Some(m) = &self.0.traction {
                    let mode = if m.direct { "Direct" } else { "Guarded" };
                    let drive = if m.brake {
                        "Brake"
                    } else if m.throttle < 0. {
                        "Reverse"
                    } else {
                        "Forward"
                    };
                    let slip = m
                        .slip
                        .iter()
                        .flatten()
                        .copied()
                        .reduce(f32::max)
                        .map_or_else(|| "–".to_owned(), |v| format!("{v:.1} m/s"));
                    pilot = format!(
                        "P1   Ship {:.0}   Frame {:.1}%   Slip {slip}",
                        ship.life,
                        100. * self.0.pressure.as_ref().unwrap().frame
                    );
                    if let Some(soil) = &self.0.soil {
                        pilot = format!(
                            "P1   Ship {:.0}   Cuts {}   Open {}   Fines {}   Slip {slip}",
                            ship.life,
                            soil.cuts,
                            soil.open().len(),
                            self.0.dust().packets
                        );
                    }
                    status = format!("P2   E   {mode}   {drive}   {:+.1} m", m.travel);
                }
                let weapon = if p2.enabled {
                    format!("Cutter {:.1} kJ", p2.charge_kj)
                } else {
                    String::from("Cannon")
                };
                status += &format!("   T   {weapon}");
            }
        }
        if let Site::Shock(hill) = self.0.site {
            let r = self.0.impact().unwrap();
            pilot = format!(
                "{hill:?}   {:.0} kJ   Lifted {}   Freed {:.2} t",
                r.work, r.marked_lifts, r.detached_tonnes
            );
            if let Some(roof) = self.0.roof() {
                let r = roof.report;
                pilot = format!(
                    "Root {:.0}%   Sag {:.1} cm   Attached {:.2} t",
                    100. * r.joints[0].integrity,
                    100. * r.sag,
                    roof.attached
                );
            }
            if let Some(f) = self.0.flexure() {
                let rupture = matches!(hill, Hill::Keystone(Floor::Rupture | Floor::Divide));
                let load = match (f.handoff, f.latest, f.stress_map()) {
                    (Some(t), _, _) if rupture => format!("Frame released at {t}"),
                    (Some(t), _, _) => format!("Floor cracked at {t}"),
                    (_, Some(r), Some(map)) => {
                        let mode = if map.cells[map.peak].stress < 0. {
                            "Compression"
                        } else {
                            "Tension"
                        };
                        format!("{mode} {:.0} kPa   Cell {}%", r.stress, r.remaining)
                    }
                    (_, Some(r), _) => format!("Bend {:.0} kPa   Cell {}%", r.stress, r.remaining),
                    _ => "No sustained load".to_owned(),
                };
                pilot = format!("{load}   Below {:.2} t", self.0.below_floor());
                if rupture {
                    pilot.push_str(&format!("   Breaks {}", f.failures.len()));
                    if f.breach.is_some() {
                        pilot.push_str(&format!("   Panels {}", f.panel_count()));
                    }
                }
            } else if let Some(c) = self.0.creep() {
                let bearing = c.latest.first().map_or_else(
                    || "No load".to_owned(),
                    |b| format!("Peak {:.0} kN   Cell {}%", b.load, b.remaining),
                );
                pilot = format!(
                    "{bearing}   Crushed {}   Fines {}",
                    c.opened,
                    self.0.dust().packets
                );
            } else if let Some(c) = self.0.collisions()
                && matches!(hill, Hill::Pinch(_))
            {
                pilot = format!(
                    "Pairs {}   Pinches {}   Opened {}   Below {:.2} t",
                    c.count,
                    c.pinches,
                    c.opened,
                    self.0.below_floor()
                );
            } else if let Some(c) = self.0.collisions()
                && matches!(hill, Hill::Cascade(_))
            {
                pilot = format!(
                    "Pairs {}   Together {}   Opened {}   Below {:.2} t",
                    c.count,
                    c.most_pairs,
                    c.opened,
                    self.0.below_floor()
                );
            } else if let Some(c) = self.0.collisions() {
                pilot = format!(
                    "Pairs {}   Peak {:.0} kJ   Opened {}   Below {:.2} t",
                    c.count,
                    c.peak,
                    c.opened,
                    self.0.below_floor()
                );
            } else if let Some(a) = self.0.landings() {
                pilot = format!(
                    "Peak {:.0} kJ   Opened {}   Below {:.2} t",
                    a.peak,
                    a.opened,
                    self.0.below_floor()
                );
            }
            if let Some(t) = w.tank_snapshot(self.0.tank) {
                let gun = if self.0.lasers().unwrap()[1].enabled {
                    "Cutter"
                } else {
                    "Home to fire"
                };
                status = format!(
                    "P2   {:.1}°   {:.0} m/s   {gun}   R to reset",
                    t.command.elevation.to_degrees(),
                    t.command.power
                );
            }
        }
        if self.0.site.rescue()
            && let Some(tool) = self.0.tunnel_cutter()
            && let Some(meter) = &self.0.pressure
        {
            let center = |x, y| p.position + Vec2::new(x, y).rotate_radians(p.wrapper_angle);
            let paired = self.0.bearings();
            let label = if let Some(span) = self.0.span() {
                let links = span
                    .joints
                    .map(|j| j.layers.iter().filter(|l| l.broken.is_none()).count());
                format!(
                    "T{}   Bonds {} {} {} {}   Drop {:.2} m   Z {:.1} kJ",
                    self.0.tick(),
                    links[0],
                    links[1],
                    links[2],
                    links[3],
                    span.sag,
                    tool.gun.charge_kj
                )
            } else if let Some([west, east]) = paired {
                let readings = [west, east].map(|s| match s.dropped {
                    Some(at) => format!("Off T{at}"),
                    None => format!(
                        "{}% {:.1}/{:.1} MN",
                        s.strength,
                        s.shear / 1000.,
                        s.limit / 1000.
                    ),
                });
                format!("T{}  L {}  R {}", self.0.tick(), readings[0], readings[1])
            } else if let Some(s) = self.0.shear() {
                if let Some(at) = s.dropped {
                    format!(
                        "T{}   Released T{at}   Sag {:.1} cm",
                        self.0.tick(),
                        s.sag * 100.
                    )
                } else {
                    format!(
                        "T{}   Link {}%   {:.2}/{:.2} MN   Sag {:.1} cm",
                        self.0.tick(),
                        s.strength,
                        s.shear / 1000.,
                        s.limit / 1000.,
                        s.sag * 100.
                    )
                }
            } else if self.0.site == Site::Shock(Hill::Gate) {
                let [lower, upper, _, link] = Excavation::strengths(&self.0);
                format!(
                    "T{}   Lower {lower}%   Upper {upper}%   Link {link}%",
                    self.0.tick()
                )
            } else {
                format!(
                    "T{}   Cutter {}°   Z {:.1} kJ   {} cuts",
                    self.0.tick(),
                    tool.degrees,
                    tool.gun.charge_kj,
                    tool.gun.cuts
                )
            };
            if let Some(t) = w.tank_snapshot(self.0.tank) {
                let at = self.0.local(t.assembly.chassis.position);
                let position = if at.x <= self.refuge() {
                    "Refuge"
                } else {
                    "Tunnel"
                };
                let gun = if self.0.lasers().unwrap()[1].enabled {
                    "Laser"
                } else {
                    "Cannon"
                };
                status = format!(
                    "{position}   Armor {:.0}   Frame {:.0}%   {gun} {:.2}°",
                    t.health,
                    meter.frame * 100.,
                    t.command.elevation.to_degrees()
                );
            }
            let offset = if paired.is_some() || self.0.span().is_some() {
                5.
            } else {
                0.
            };
            let (at, zoom) = if self.0.site.under_slab() {
                (center(-5. + offset, 36.), 54_f32)
            } else {
                (center(-2., 30.), 33_f32)
            };
            return vec![
                self.view(at, zoom.max(zoom / aspect), label),
                self.view(center(-7. + offset, 20.), 16_f32.max(21. / aspect), status),
            ];
        }
        if let Some(r) = self.0.runout() {
            let at = |x, y| p.position + Vec2::new(x, y).rotate_radians(p.wrapper_angle);
            if self.overhang() {
                let tick = self.0.tick();
                let gap = self.0.clearance().map(|c| c.gap());
                let first = self.0.fault().and_then(|r| r.falls.first());
                let detail = match self.1.opening {
                    Some(Opening::Escape(t)) if tick + 1 < t => format!("Take over at T{t}"),
                    Some(Opening::Escape(Escape::SHOT)) => "Home fires    Num 6 drives".to_owned(),
                    Some(Opening::Escape(_)) => "Num 6 drives    Num 4 reverses".to_owned(),
                    _ => match (gap, r.first, first) {
                        (Some(g), _, _) if g > 0. => format!("Clear by {g:.2} m"),
                        (_, Some(h), _) => format!("Rock contact T{}", h.tick),
                        (_, _, Some(f)) => format!("{:.2} t released", f.tonnes),
                        _ => "R resets".to_owned(),
                    },
                };
                if self.1.opening.is_none()
                    && let Some(m) = &self.0.pressure
                    && m.loss.is_none()
                {
                    status = format!(
                        "Armor {:.0}    Frame {:.1}%    Work {:.0} kJ",
                        m.armor,
                        m.frame * 100.,
                        m.steady_kj + m.impact_kj
                    );
                }
                let label = format!("T{tick}   {detail}");
                return vec![
                    self.view(at(2., 46.), 33_f32.max(39. / aspect), label),
                    self.view(at(10., 37.), 14_f32.max(22. / aspect), status),
                ];
            }
            if let Some(chain) = &r.reaction {
                let cells: usize = chain.craters.iter().map(|h| h.cells.len()).sum();
                let depth = chain
                    .craters
                    .iter()
                    .map(|h| h.generation)
                    .max()
                    .unwrap_or(0);
                let label = format!(
                    "T{}   {} cells opened   {} generations",
                    self.0.tick(),
                    cells,
                    depth
                );
                if self.1.opening.is_some() {
                    status = "Home fires    PageDown + Num 4/6 aims".to_owned();
                } else if let Some(mark) = chain.craters.last() {
                    let source = mark.parent.map_or_else(
                        || "Shell".to_owned(),
                        |i| format!("{:.2} t from T{}", mark.incoming, chain.craters[i].tick),
                    );
                    status = format!(
                        "{source}   T{}   +{} cells   R reset",
                        mark.tick,
                        mark.cells.len()
                    );
                }
                return vec![
                    self.view(at(-5., 44.), 30_f32.max(30. / aspect), label),
                    self.view(at(0., 38.), 15_f32.max(23. / aspect), status),
                ];
            }
            if let Some(flow) = &self.0.flow {
                let label = format!(
                    "T{}   Z cuts   {:.2} t past gauge   {} packed",
                    self.0.tick(),
                    flow.beyond as f32 * 0.25,
                    flow.packed.len()
                );
                if let Some(run) = self.1.opening {
                    status = if self.0.tick() + 1 < run.trigger() {
                        format!(
                            "Opening   T{} / {}   Take over at the shot",
                            self.0.tick(),
                            run.trigger()
                        )
                    } else {
                        "Ready   Home fires   PgDn + 4/6 aims   R resets".into()
                    };
                } else if let Some(cut) = self.0.impact().and_then(|r| r.excavated.as_deref()) {
                    status = format!(
                        "Dug {:.2} t   {} refilled   {} reopened   R reset",
                        cut.cells() as f32 * 0.25,
                        flow.reformed.len(),
                        flow.reopened
                    );
                } else if let Some(tick) = flow.touch {
                    status = format!(
                        "Fill hit T{}   {:.2} m blocked   T weapon   R reset",
                        tick,
                        self.0.rockfall().unwrap().buried
                    );
                }
                return vec![
                    self.view(at(-2., 43.), 30_f32.max(34. / aspect), label),
                    self.view(at(0., 37.5), 14_f32.max(23. / aspect), status),
                ];
            }
            let label = format!(
                "T{}   Z cuts   {} stages   +{:.2} t",
                self.0.tick(),
                r.stages.len(),
                self.0.landings().unwrap().detached.max(0.)
            );
            if let Some(f) = r.strongest {
                status = format!(
                    "Hit T{}   {:.2} t   {:.1} kN s   R reset",
                    f.tick, f.tonnes, f.impulse
                );
            }
            return vec![
                self.view(at(-2., 43.), 30_f32.max(39. / aspect), label),
                self.view(at(2., 37.), 18_f32.max(25. / aspect), status),
            ];
        }
        if let Some(r) = self.0.fault() {
            let at = |x, y| p.position + Vec2::new(x, y).rotate_radians(p.wrapper_angle);
            let label = if let Some(b) = self.0.shatter().and_then(|s| s.strongest.as_ref()) {
                format!(
                    "T{}   Impact {:.1} kJ   {} breaks   {} pieces",
                    self.0.tick(),
                    b.work,
                    b.breaks.len(),
                    b.pieces.len()
                )
            } else {
                format!(
                    "T{}   Cracks {}   Loose {:.2} t   Peak {:.2}×",
                    self.0.tick(),
                    r.cracks.len(),
                    self.0.detached_tonnes(),
                    r.peak.ratio()
                )
            };
            return vec![
                self.view(at(-3., 39.), 20_f32.max(28. / aspect), label),
                self.view(at(-3., 37.5), 11_f32.max(15. / aspect), status),
            ];
        }
        let (center, overview) = if let Some(tool) = self.0.tunnel_cutter() {
            status = format!(
                "Up/down  {}°   Z  {:.1} kJ   {} cuts   R reset",
                tool.degrees, tool.gun.charge_kj, tool.gun.cuts
            );
            let chamber = p.position + Vec2::new(-1.75, 20.75).rotate_radians(p.wrapper_angle);
            (chamber, 14f32.max(14. / aspect))
        } else {
            (center, overview)
        };
        vec![
            self.view(center, overview, pilot),
            self.view(focus, height, status),
        ]
    }
    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::GameKey;
    use scenario_spacewars::siege::STEP;

    #[test]
    fn a_driver_can_take_over_during_the_fall() {
        let run = Opening::Escape(168);
        let mut game = Trial(
            run.start(7),
            Controls {
                opening: Some(run),
                ..Default::default()
            },
        );
        let mut input = ClientInput::default();
        for _ in 0..172 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        assert_eq!(game.0.tick(), 167);
        assert_eq!(game.0.world.terrain_cannon_hits(), 1);
        input.press(GameKey::P2TurnRight);
        for _ in 168..=422 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        assert!(game.0.runout().unwrap().first.is_none());
        assert!(game.0.clearance().unwrap().gap() > 0.);
    }

    #[test]
    fn the_chain_opens_with_a_live_gun_and_no_cutter() {
        let run = Opening::Chain(ChainTrial::RUNS[0][1]);
        let mut game = Trial(
            run.start(7),
            Controls {
                opening: Some(run),
                ..Default::default()
            },
        );
        let mut input = ClientInput::default();
        for _ in 0..run.trigger() + 3 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        assert_eq!(game.0.tick(), 60);
        assert_eq!(game.0.world.terrain_cannon_hits(), 0);
        input.press(GameKey::P2ZoomOut);
        let fire = game.map_input(&mut input, false);
        game.step(&fire, STEP);
        input.release(GameKey::P2ZoomOut);
        for _ in 62..=320 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        assert_eq!(game.0.world.terrain_cannon_hits(), 1);
        let marks = &game.0.runout().unwrap().reaction.as_ref().unwrap().craters;
        assert!(marks.iter().any(|h| h.generation == 3));
    }

    #[test]
    fn opening_waits_for_the_player_and_home_fires_the_live_shot() {
        let run = SecondStrike::RUNS[0][1];
        let mut game = Trial(
            run.start(7),
            Controls {
                opening: Some(Opening::Second(run)),
                ..Default::default()
            },
        );
        let mut input = ClientInput::default();
        for _ in 0..run.trigger() + 3 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        assert_eq!(game.0.tick(), 707);
        assert_eq!(game.0.world.terrain_cannon_hits(), 0);
        input.press(GameKey::P2ZoomOut);
        let fire = game.map_input(&mut input, false);
        game.step(&fire, STEP);
        input.release(GameKey::P2ZoomOut);
        for _ in 709..=811 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        assert_eq!(game.0.tick(), 811);
        assert_eq!(
            game.0.impact().unwrap().excavated.as_ref().unwrap().cells(),
            24
        );
    }

    #[test]
    fn quarry_can_aim_and_cut_without_firing_the_vehicles() {
        let mut game = Trial(
            Siege::new(7, Site::Shock(Hill::Keystone(Floor::Quarry))),
            Controls::default(),
        );
        let mut input = ClientInput::default();
        input.press(GameKey::NesDown);
        let actions = game.map_input(&mut input, false);
        game.step(&actions, STEP);
        assert_eq!(game.0.tunnel_cutter().unwrap().degrees, 89);
        input.release(GameKey::NesDown);
        input.press(GameKey::NesUp);
        input.press(GameKey::NesA);
        for _ in 0..20 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        let t = game.0.tunnel_cutter().unwrap();
        assert_eq!((t.degrees, t.gun.cuts, t.gun.charge_kj), (90, 1, 65.));
        assert!(game.0.lasers().unwrap().iter().all(|g| g.beam.is_none()));
        input.release(GameKey::NesA);
        input.release(GameKey::NesUp);
        let actions = game.map_input(&mut input, false);
        game.step(&actions, STEP);
        let t = game.0.tunnel_cutter().unwrap();
        assert!(t.gun.beam.is_none());
        assert_eq!(t.gun.charge_kj, 65.);
    }

    #[test]
    fn traction_waits_for_input_and_toggles_only_on_a_press() {
        let mut game = Trial(
            Siege::recovery(7, Recovery::Exit, true),
            Controls::default(),
        );
        game.step(&[], scenario_spacewars::siege::STEP);
        assert_eq!(game.0.elapsed(), 0);
        for (down, direct) in [(true, false), (true, false), (false, false), (true, true)] {
            let actions = if down {
                vec![Action::scenario(DRIVE, vec![])]
            } else {
                vec![]
            };
            game.step(&actions, scenario_spacewars::siege::STEP);
            assert_eq!(game.0.traction.as_ref().unwrap().direct, direct);
        }
    }

    #[test]
    fn holding_the_tool_key_switches_once() {
        let mut game = Trial(Siege::new(7, Site::Ridge), Controls::default());
        let mut input = ClientInput::default();
        for (pressed, enabled) in [(true, true), (true, true), (false, true), (true, false)] {
            if pressed {
                input.press(GameKey::TerrainTool)
            } else {
                input.release(GameKey::TerrainTool)
            }
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
            assert_eq!(game.0.lasers().unwrap()[1].enabled, enabled);
        }
    }
    #[test]
    fn the_opening_waits_and_each_seat_controls_its_own_vehicle() {
        let mut game = Trial(Siege::new(7, Site::Crag), Controls::default());
        let mut input = ClientInput::default();
        let idle = game.map_input(&mut input, false);
        game.step(&idle, STEP);
        assert_eq!(game.0.tick(), 0);
        input.press(GameKey::P1Cannon);
        input.press(GameKey::P2TurnRight);
        for _ in 0..18 {
            let actions = game.map_input(&mut input, false);
            game.step(&actions, STEP);
        }
        assert_eq!(game.0.world.ships[0].turn, 0.);
        assert!(game.0.detached_tonnes() > 350.);
        assert_eq!(
            game.0
                .world
                .tank_snapshot(game.0.tank)
                .unwrap()
                .command
                .drive,
            1.
        );
    }
}
