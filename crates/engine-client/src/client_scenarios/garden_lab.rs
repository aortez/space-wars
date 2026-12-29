use std::time::Duration;

use engine_common::{Action, RenderFrame, Scenario, Settings, StepResult, TickModel};
use scenario_garden_lab::{Command, GardenLabScenario, GardenLabState};

use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::input::{ClientInput, GameKey};
use crate::render::{FrameLayout, Viewport};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "garden-lab",
    launcher_category: crate::client_scenarios::LauncherCategory::Extra,
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: false,
        player_zoom: false,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Garden Lab: up/down chooses a control; Space or gamepad bottom face activates it. Left/right moves the opaque shade. Controls include pause/step, speed, light, nutrients, water, shade, inspection, cutting, fresh planting, tissue limits 1–128 and spread 0–8 cells. Limits apply in place; full supplies do not guarantee affordable growth. R restarts; Esc/Start opens host pause. Green living, amber stressed, grey dead; cyan lines show real connections. A pink outline identifies the selected tissue. Physiology ticks are 1000ms, default viewing is 1x, maximum 16x, run limit 480 ticks. Moss controls place deliberate patches on dirt and a movable rock, turn the rock, break its edge, remove it or scrape a strip; olive moss tolerates the dim room, while darkness and the rock's shaded underside still kill it. Light also cycles to dark. Choose Clipping trial to compare automatic rooting of five cuts on the same soil. Space resumes the trial, and Step 0.2 seconds shows landing and growth. Choose Grass seed trial to start a fresh bed at 4x. Green seed heads ripen to gold, shed seeds and wither. Mint shoots mark new patches. Turn Water off as a seed falls, then back on to wake it before it expires. Shade lets a seed sprout but starves its shoot. The last control shows the tree bed, a conifer beside grass with its own controls and clock (16x to start, up to 64x, 2000-tick run): its sun shines a little from the left, from overhead or a little from the right, its tree's wood and needles let part of the light through, bids show yellow when won, red when refused and grey when outbid, and a control cuts the selected or lowest branch. Physical wood hangs the trees' wood on hinges under gravity as they grow: light or heavy snow lands on the selected wood or else the lowest branch's tip, a branch that breaks, is cut or is shed falls to the dirt as grey dead wood, and a tree that dies stands as dead wood until the bed's 256 dead segments are full and the oldest are cleared.",
    create,
};

pub(crate) struct GardenLabClientScenario {
    pub(crate) state: GardenLabState,
    held: std::cell::Cell<[bool; 5]>,
}

fn create(
    seed: u64,
    _settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(GardenLabClientScenario {
        state: GardenLabScenario::init((), seed),
        held: std::cell::Cell::new([false; 5]),
    }))
}

impl ClientScenario for GardenLabClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }

    fn tick_model(&self) -> TickModel {
        GardenLabScenario::tick_model()
    }

    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        GardenLabScenario::step(&mut self.state, actions, dt)
    }

    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        let buttons = input.nes_controller_buttons(0);
        use engine_nes::ControllerButtons as B;
        let now = [
            input.is_pressed(GameKey::NesUp) || buttons.contains(B::UP),
            input.is_pressed(GameKey::NesDown) || buttons.contains(B::DOWN),
            input.is_pressed(GameKey::P1Laser) || buttons.contains(B::B),
            input.is_pressed(GameKey::NesLeft) || buttons.contains(B::LEFT),
            input.is_pressed(GameKey::NesRight) || buttons.contains(B::RIGHT),
        ];
        let old = self.held.replace(now);
        [
            Command::Previous,
            Command::Next,
            Command::Activate,
            Command::Left,
            Command::Right,
        ]
        .into_iter()
        .enumerate()
        .filter(|(i, _)| now[*i] && !old[*i])
        .map(|(_, c)| c.action())
        .collect()
    }

    fn render_frames(&self, _viewport: Viewport) -> Vec<RenderFrame> {
        vec![GardenLabScenario::render_frame(&self.state)]
    }

    fn runtime_diagnostics(&self) -> String {
        use engine_core::plants::{Exposure, Observation, Role, Tissue};
        let s = &self.state;
        let o = s.plants.observe();
        // Grass records keep their original fields; moss adds its last light
        // sample, surface supply, current contact and, on the rock, world point.
        let record = |o: &Observation,
                      t: &Tissue,
                      on_rock: bool,
                      exposure: Option<&Exposure>,
                      world: Option<[f32; 2]>| {
            let mut v = serde_json::json!({
                "id":t.id,"organism":t.organism,"role":format!("{:?}",t.role),
                "cell":t.cell,"health":t.health,"shade":t.shade_ticks,"shortage":t.shortage_ticks,
                "stores":t.stores,"size":t.size,"development":t.development,"invested":t.invested,
                "next_cost":o.config.development_target(t.role, t.size).map_or([0;3], |target| std::array::from_fn::<_,3,_>(|i|u64::from(t.development[i] < target[i]))),"policy":t.policy,"allocation":t.allocation,"support":format!("{:?}",t.support),
            });
            if t.role == Role::Moss {
                let surface = o.ledger.surfaces.get(&t.id).map(|r| {
                    serde_json::json!({"eligible":r.eligible,"offered":r.offered,"accepted":r.accepted,"overflow":r.overflow})
                });
                v["light"] = serde_json::json!(exposure.map(|e| e.light));
                v["surface"] = serde_json::json!(surface);
                v["contact"] =
                    serde_json::json!(s.surface_contact(on_rock, t).map(|c| format!("{c:?}")));
                v["world"] = serde_json::json!(world);
            }
            v
        };
        let tissues: Vec<_> = o
            .tissues
            .iter()
            .map(|t| record(&o, t, false, s.exposure.get(&t.id), None))
            .collect();
        let mut rock_tissues = Vec::new();
        let rock = s.rock.as_ref().map(|r| {
            let ro = r.plants.observe();
            let motion = s.world().motion(r.body());
            rock_tissues = ro
                .tissues
                .iter()
                .map(|t| {
                    let world = motion.map(|m| {
                        let local = r
                            .terrain()
                            .cell_center(engine_terrain::CellCoord::new(t.cell[0], t.cell[1]));
                        let v = m.position + local.rotate_radians(m.angle);
                        [v.x, v.y]
                    });
                    record(&ro, t, true, r.exposure.get(&t.id), world)
                })
                .collect();
            serde_json::json!({
                "removed":r.removed,"broken":r.broken,"quarter_turns":r.quarter_turns,
                "angle":motion.map(|m| m.angle),"position":motion.map(|m| [m.position.x, m.position.y]),
                "tick":ro.tick,"tissues":rock_tissues,"connections":ro.connections,
                "intake":ro.ledger.intake,"maintenance":ro.ledger.maintenance,
                "growth":ro.ledger.growth,"loss":ro.ledger.loss,"unmet":ro.ledger.unmet,
                "decisions":format!("{:?}",r.plan),
                "work":[r.work.rays,r.work.footprint_tests,r.work.collider_records],
            })
        });
        // The tree bed's tissue records add each tissue's last light reading,
        // null where it takes none, and each of the trees' points' kind, bid
        // and outcome from the last decision, with what held the point then,
        // null where nothing did. A point born since has not bid. Each tree
        // of the grove gives its organism, the seed's cell, the organism
        // whose cone dropped it, if one did, whether it has sprouted, and its
        // balance as its brain saw it at the last decision, null while its
        // wood was at rest.
        let tree_bed = s.tree_bed.as_ref().map(|bed| {
            let bo = bed.plants.observe();
            let owner: std::collections::BTreeMap<u64, u64> =
                bo.tissues.iter().map(|t| (t.id, t.organism)).collect();
            let seen = |organism: u64| {
                bed.rounds
                    .iter()
                    .filter_map(|r| r.records.first())
                    .find(|r| owner.get(&r.view.point.tissue) == Some(&organism))
                    .and_then(|r| r.view.whole.balance)
            };
            let trees: Vec<_> = bed
                .grove
                .trees
                .iter()
                .map(|tree| {
                    let organism = tree.organism(&bo);
                    let balance = organism.and_then(seen).map(|b| {
                        serde_json::json!({
                            "lean":b.lean,"center":b.center,"mass":b.mass,
                            "anchors":b.anchors,"anchor_load":b.anchor_load,
                            "hinge_load":b.hinge_load,"capacity":b.capacity,
                            "failing":b.failing,"lost":b.lost,
                        })
                    });
                    serde_json::json!({
                        "organism":organism,"origin":tree.origin,
                        "parent":organism.and_then(|o| bo.parents.get(&o)),
                        "sprouted":tree.own(&bo).any(|t| t.role == Role::Wood),
                        "balance":balance,
                    })
                })
                .collect();
            let records: Vec<_> = bo
                .tissues
                .iter()
                .map(|t| {
                    let mut v = record(&bo, t, false, bed.exposure.get(&t.id), None);
                    v["light"] = serde_json::json!(bed.exposure.get(&t.id).map(|e| e.light));
                    if let Some(r) = bed.record(t.id) {
                        v["kind"] = serde_json::json!(format!("{:?}", r.view.point.kind));
                        v["bid"] = serde_json::json!(format!("{:?}", r.bid.action));
                        v["priority"] = serde_json::json!(r.bid.priority);
                        v["outcome"] = serde_json::json!(format!("{:?}", r.outcome));
                        v["hold"] = serde_json::json!(r.view.point.hold.map(|h| {
                            serde_json::json!({"load":h.load,"integrity":h.integrity})
                        }));
                    }
                    v
                })
                .collect();
            let selected = bed
                .selection()
                .and_then(|t| records.iter().find(|v| v["id"] == t.id).cloned());
            // The wood as bodies: whether it is physical, each living wood
            // tissue's hinge with its load over its safe limit, its turn in
            // radians and how far its wood's end hangs below its cell, the
            // snow, the dead wood against its cap with each of its tangles'
            // pieces, segments and how high above the dirt its lowest segment
            // lies, the wood among it that fell from a living tree and lives
            // on, each with its organism, segments, tissues, how many of them
            // live and the stores they have left, what keeping the bodies in
            // step with growth has done, and the bodies and colliders the
            // world holds.
            let hinges: Vec<_> = bed
                .hinges()
                .iter()
                .map(|h| {
                    serde_json::json!({
                        "tissue":h.tissue,"cell":h.cell,"utilization":h.utilization,
                        "turn":h.turn,"droop":h.droop,
                    })
                })
                .collect();
            let snow = bed.wood.snow.map(|s| {
                serde_json::json!({
                    "mass":s.mass,"heavy":s.heavy(),"on":s.on,"fastened":s.fastened,"share":s.share(),
                    "parting":s.parting,
                })
            });
            let tangles: Vec<_> = bed
                .tangles()
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "tangle":t.tangle,"pieces":t.pieces,"segments":t.segments,"lowest":t.lowest,
                    })
                })
                .collect();
            let fallen: Vec<_> = bed
                .fallen()
                .iter()
                .map(|f| {
                    serde_json::json!({
                        "organism":f.organism,"segments":f.segments,"tissues":f.tissues,
                        "living":f.living,"stores":f.stores,
                    })
                })
                .collect();
            // The roots that hold: each gripping root's anchor with its load
            // over its safe limit and the force it carries along its root and
            // across it, how far each living tree's root plate has turned in
            // radians, the roots that have pulled out, the anchors the load
            // broke and the trees it uprooted. Then the dead trees' root
            // plates, with each of their anchors' cell and the dirt it grips.
            // Then the wind: its name, and its push now as it rises or drops.
            let anchors: Vec<_> = bed
                .anchors()
                .iter()
                .map(|a| {
                    serde_json::json!({
                        "tissue":a.tissue,"cell":a.cell,"dirt":a.dirt.value(),
                        "utilization":a.utilization,"pull":a.pull,
                    })
                })
                .collect();
            let leans: Vec<_> = bed
                .leans()
                .iter()
                .map(|(organism, turn)| serde_json::json!({"organism":organism,"turn":turn}))
                .collect();
            let dead_anchors: Vec<_> = bed
                .wood
                .dead_plates
                .iter()
                .flat_map(|d| d.plate.anchors.values())
                .map(|h| serde_json::json!({"cell":h.cell,"dirt":h.dirt.entity.value()}))
                .collect();
            let roots = serde_json::json!({
                "anchors":anchors,"leans":leans,"pulled":bed.wood.pulled.len(),
                "pulls":bed.wood.pulls,"uprooted":bed.wood.uprooted,
                "dead_plates":bed.wood.dead_plates.len(),"dead_anchors":dead_anchors,
                "summary":bed.roots_summary(),
            });
            let wind = serde_json::json!({
                "name":scenario_garden_lab::WINDS[bed.wood.wind.level].0,
                "level":bed.wood.wind.level,"push":bed.wood.wind.push,
            });
            let w = bed.wood.work;
            let work = serde_json::json!({
                "grown":w.grown,"reshaped":w.reshaped,"died":w.died,"cleared":w.cleared,
                "refused":w.refused,"refusal":w.refusal.map(|(tissue, why)| serde_json::json!({
                    "tissue":tissue,"why":format!("{why:?}"),
                })),
            });
            let wood = serde_json::json!({
                "physical":bed.wood.physical,"hinges":hinges,"snow":snow,
                "dead":bed.wood.dead.len(),"max_dead":bed.wood.max_dead,"breaks":bed.wood.breaks,
                "parting":bed.wood.dead.iter().filter(|d| d.parting).count(),"tangles":tangles,
                "fallen":fallen,
                "work":work,"bodies":bed.world().body_count(),"colliders":bed.world().collider_count(),
                "summary":bed.wood_summary(),"roots":roots,"wind":wind,
            });
            // The dirt as trenches have left it: the trenches dug, the cells
            // they hold open, the cells filled back in and the anchors they
            // laid bare, then each loose block of dirt with its entity, its
            // cells, where it lies and its turn in radians, the anchors that
            // grip it and the roots it fed at the last decision.
            let blocks: Vec<_> = bed
                .blocks()
                .iter()
                .map(|b| {
                    serde_json::json!({
                        "entity":b.entity.value(),"cells":b.cells,
                        "position":[b.position.x, b.position.y],"angle":b.angle,
                        "anchors":b.anchors,"roots":b.roots,
                    })
                })
                .collect();
            let dirt = serde_json::json!({
                "trenches":bed.dirt.trenches,"open":bed.dirt.dug.len(),"filled":bed.dirt.filled,
                "bared":bed.dirt.bared,"blocks":blocks,"summary":bed.dirt_summary(),
            });
            serde_json::json!({
                "tick":bo.tick,"seed":bo.seed,
                "run_state":if bo.tick >= scenario_garden_lab::TREE_MAX_TICKS { "complete" } else if bed.paused { "lab_paused" } else { "running" },
                "paused":bed.paused,"speed":bed.speed,"pending_ns":bed.pending_ns(),"dropped_ms":bed.dropped_ms,
                "intensity":bed.intensity,"sun":scenario_garden_lab::SUNS[bed.sun].0,
                "availability":bed.availability,"shade":bed.shade,"shade_x":bed.shade_x,
                "inspect":bed.inspect,"bids":bed.bids,"control":bed.control,"cuts":bed.cuts,
                "tree_summary":bed.tree_summary(),"grove_summary":bed.grove_summary(),
                "grass_summary":bed.grass_summary(),"bid_summary":bed.bid_summary(),
                "trees":trees,"dropped":bed.dropped,"cleared":bed.cleared,
                "tissues":records,"selected_tissue":selected,"connections":bo.connections,
                "intake":bo.ledger.intake,"maintenance":bo.ledger.maintenance,
                "growth":bo.ledger.growth,"loss":bo.ledger.loss,"unmet":bo.ledger.unmet,
                "probes":bed.probes,"work":[bed.work.rays,bed.work.footprint_tests,bed.work.collider_records],
                "wood":wood,"dirt":dirt,
            })
        });
        // Selection walks bed tissue, then standing rock tissue.
        let standing = if s.standing_rock().is_some() {
            &rock_tissues[..]
        } else {
            &[]
        };
        let combined: Vec<_> = tissues.iter().chain(standing).collect();
        let selected = combined
            .get(s.selected % combined.len().max(1))
            .map(|v| (*v).clone());
        format!(
            "garden_lab={}",
            serde_json::json!({
                "biological_state":format!("{:?}",o),"current_decisions":format!("{:?}",s.current_plan()),
                "seed_trial":s.seed_trial,"seeds":{"head":o.grass_seeds.head.as_ref().map(|h| (h.shoot,h.stage(o.tick))),"pending":o.grass_seeds.pending.is_some(),"moist_ticks":o.grass_seeds.pending.as_ref().map(|s|s.moist_ticks),"sprouted":o.grass_seeds.sprouted,"expired":o.grass_seeds.expired,"parents":o.parents},
                "run_state":if o.tick >= scenario_garden_lab::MAX_TICKS { "complete" } else if s.paused { "lab_paused" } else { "running" },
                "tissue_limit":s.grass.traits.max_tissues,"spread_radius":s.grass.traits.radius,
                "pending_ns":s.pending_ns(),"growth_summary":s.growth_summary(),"admission_summary":s.admission_summary(),"admission_tick":o.ledger.tick,"admission":format!("{:?}",o.ledger.results),
                "configuration":format!("{:?}",o.config),"profile":format!("{:?}",s.grass.traits),"tick":o.tick,"seed":o.seed,"paused":s.paused,"speed":s.speed,
                "intensity":s.intensity,"availability":s.availability,"shade":s.shade,
                "shade_x":s.shade_x,"inspect":s.inspect,"control":s.control,
                "tissues":tissues,"selected_tissue":selected,"connections":o.connections,
                "intake":o.ledger.intake,"maintenance":o.ledger.maintenance,
                "growth":o.ledger.growth,"loss":o.ledger.loss,"unmet":o.ledger.unmet,
                "moss":{
                    "placed":s.moss.is_some(),"summary":s.moss_summary(),
                    "decisions":format!("{:?}",s.moss_plan),"rock":rock,
                },
                "view":if s.showing_tree { "tree" } else if s.clippings.is_some() { "clippings" } else { "grass" },"clippings":s.clippings.as_ref().map(|c|c.diagnostics(&o)),"tree_bed":tree_bed,
            })
        )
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
    use crate::thruster_visual_tests::{raster, svg, write_png};
    #[test]
    fn garden_render_contract_keyboard_and_controller_limits_are_edge_triggered() {
        use crate::input::{GamepadInput, GamepadSeatInput};
        use std::{cell::RefCell, rc::Rc};
        for controller in [false, true] {
            let pads = Rc::new(RefCell::new(GamepadInput::default()));
            let mut input = ClientInput::new(Rc::clone(&pads));
            let mut client = GardenLabClientScenario {
                state: GardenLabScenario::init((), 42),
                held: std::cell::Cell::new([false; 5]),
            };
            client.state.paused = true;
            // Up wraps through the moss controls to the tissue-increase row.
            for _ in 0..scenario_garden_lab::CONTROLS.len() - 14 {
                if controller {
                    pads.borrow_mut().set_seat(
                        0,
                        GamepadSeatInput {
                            connected: true,
                            dpad_up: true,
                            ..Default::default()
                        },
                    );
                } else {
                    input.press(GameKey::NesUp);
                }
                let a = client.map_input(&mut input, false);
                client.step(&a, Duration::ZERO);
                assert!(client.map_input(&mut input, false).is_empty());
                pads.borrow_mut().set_seat(0, GamepadSeatInput::default());
                input.release(GameKey::NesUp);
                client.map_input(&mut input, false);
            }
            assert_eq!(client.state.control, 14);
            let before = client.state.plants.clone();
            if controller {
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        south: true,
                        ..Default::default()
                    },
                );
            } else {
                input.press(GameKey::P1Laser);
            }
            let a = client.map_input(&mut input, false);
            client.step(&a, Duration::ZERO);
            assert_eq!(client.state.grass.traits.max_tissues, 33);
            assert_eq!(client.state.plants, before);
            assert!(client.map_input(&mut input, false).is_empty());
        }
    }
    #[test]
    fn garden_render_contract_moss_patches_rock_and_lifecycle_colors() {
        let output =
            std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir).unwrap();
        }
        let near = |p: &slint::Rgb8Pixel, c: [u8; 3]| {
            (i16::from(p.r) - i16::from(c[0])).abs() < 12
                && (i16::from(p.g) - i16::from(c[1])).abs() < 12
                && (i16::from(p.b) - i16::from(c[2])).abs() < 12
        };
        let capture = |name: &str, s: &GardenLabState| -> Vec<[usize; 3]> {
            let frame = GardenLabScenario::render_frame(s);
            let mut counts = Vec::new();
            for (w, h) in [(1280.0, 720.0), (800.0, 480.0)] {
                let viewport = Viewport::new(w, h);
                let pixels = raster(&frame, viewport);
                let count = |c: [u8; 3]| pixels.as_slice().iter().filter(|p| near(p, c)).count();
                counts.push([
                    count([115, 184, 46]),
                    count([92, 97, 107]),
                    count([128, 102, 102]),
                ]);
                let export = svg(&frame, viewport);
                assert!(!export.contains("NaN"));
                if let Some(dir) = &output {
                    let stem = format!("moss-{name}-{}x{}", w as u32, h as u32);
                    write_png(&dir.join(format!("{stem}-raster.png")), &pixels);
                    std::fs::write(dir.join(format!("{stem}-vector.svg")), &export).unwrap();
                }
                if name == "dim-growth" {
                    assert!(export.contains("#73b82e"), "vector moss fill absent");
                }
            }
            if let Some(dir) = &output {
                let state = serde_json::json!({"simulation_seconds":s.plants.observe().tick,
                    "summary":s.moss_summary(),"preview_only":true});
                std::fs::write(
                    dir.join(format!("moss-{name}-state.json")),
                    serde_json::to_vec_pretty(&state).unwrap(),
                )
                .unwrap();
            }
            counts
        };
        let mut s = GardenLabScenario::init((), 42);
        s.command(Command::PlaceMoss);
        s.command(Command::Light);
        for _ in 0..120 {
            s.tick();
        }
        for [moss, rock, _] in capture("dim-growth", &s) {
            assert!(moss > 20, "moss invisible: {moss}");
            assert!(rock > 20, "rock invisible: {rock}");
        }
        s.command(Command::TurnRock);
        s.command(Command::TurnRock);
        let physiology = engine_core::plants::grass::physiology();
        for _ in 0..physiology.grace_ticks + 100 / u32::from(physiology.damage_per_tick) + 2 {
            s.tick();
        }
        for [moss, _, dead] in capture("inverted-dieback", &s) {
            assert!(moss > 20, "surviving moss invisible");
            assert!(dead > 20, "dead moss invisible: {dead}");
        }
        s.command(Command::RemoveRock);
        for [_, rock, _] in capture("rock-removed", &s) {
            assert_eq!(rock, 0, "removed rock still drawn");
        }
    }
    #[test]
    fn garden_render_contract_selected_target_matches_diagnostics() {
        let mut client = GardenLabClientScenario {
            state: GardenLabScenario::init((), 42),
            held: std::cell::Cell::new([false; 5]),
        };
        for _ in 0..10 {
            client.state.tick();
        }
        let mut centers = Vec::new();
        for expected in [1, 2] {
            let details = client.runtime_diagnostics();
            let v: serde_json::Value =
                serde_json::from_str(details.strip_prefix("garden_lab=").unwrap()).unwrap();
            let selected = &v["selected_tissue"];
            assert_eq!(selected["id"], expected);
            assert_eq!(selected, &v["tissues"][(expected - 1) as usize]);
            let frame = GardenLabScenario::render_frame(&client.state);
            assert!(frame.layers.iter().flat_map(|l|&l.primitives).any(|p|matches!(p,engine_common::RenderPrimitive::Text(t) if t.text.starts_with(&format!("Tissue {expected} |")))));
            let viewport = Viewport::new(800.0, 480.0);
            let image = raster(&frame, viewport);
            let pixels: Vec<_> = image
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(_, p)| p.r > 220 && p.g < 100 && p.b > 220)
                .collect();
            assert!(pixels.len() > 20);
            let x = 400.0 + (selected["cell"][0].as_f64().unwrap() + 0.5 - 8.0) * 480.0 / 22.0;
            let y = 240.0 - (selected["cell"][1].as_f64().unwrap() + 0.5 - 4.0) * 480.0 / 22.0;
            assert!(
                pixels
                    .iter()
                    .all(|(i, _)| ((*i % 800) as f64 - x).abs() < 0.6 * 480.0 / 22.0
                        && (*i / 800) as f64 > y - 2.0 * 480.0 / 22.0
                        && ((*i / 800) as f64) < y + 0.6 * 480.0 / 22.0)
            );
            if let Some(dir) =
                std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from)
            {
                std::fs::create_dir_all(&dir).unwrap();
                write_png(
                    &dir.join(format!("selected-{expected}-800x480-raster.png")),
                    &image,
                );
                std::fs::write(
                    dir.join(format!("selected-{expected}-800x480-vector.svg")),
                    svg(&frame, viewport),
                )
                .unwrap();
            }
            centers.push(y);
            client.state.command(Command::Select);
        }
        assert!(
            centers[1] < centers[0],
            "selection did not move from root to shoot"
        );
    }
    #[test]
    fn garden_render_contract_grass_seed_and_new_patch_are_visible() {
        let mut s = GardenLabScenario::init((), 42);
        s.command(Command::SeedTrial);
        for _ in 0..42 {
            s.tick();
        }
        let ripe = s.plants.observe();
        assert!(ripe.grass_seeds.head.is_some() && ripe.grass_seeds.pending.is_some());
        // Isolate the two gold objects so the head cannot hide a missing seed.
        let mut head = GardenLabScenario::render_frame(&s);
        head.layers.retain(|l| l.z == 3);
        s.tick();
        let mut flight = GardenLabScenario::render_frame(&s);
        flight.layers.retain(|l| l.z == 4);
        // Root at 46, then each patch gets a turn. The first blade is paid at 48.
        for _ in 43..48 {
            s.tick();
        }
        let grown = s.plants.observe();
        assert!(grown.tissues.iter().any(|t| {
            grown.parents.contains_key(&t.organism) && t.role == engine_core::plants::Role::Shoot
        }));
        let sprout = GardenLabScenario::render_frame(&s);
        for (w, h) in [(800., 480.), (1280., 720.)] {
            let viewport = Viewport::new(w, h);
            let gold = |frame: &RenderFrame| {
                raster(frame, viewport)
                    .as_slice()
                    .iter()
                    .filter(|p| p.r > 245 && (190..=205).contains(&p.g) && p.b < 55)
                    .count()
            };
            let grains = gold(&head);
            let seed = gold(&flight);
            let mint = raster(&sprout, viewport)
                .as_slice()
                .iter()
                .filter(|p| p.r < 45 && p.g > 230 && (180..=205).contains(&p.b))
                .count();
            assert!(
                grains > 20 && seed > 8 && mint > 20,
                "{w}x{h} grains {grains} seed {seed} sprout {mint}"
            );
        }
    }

    #[test]
    fn garden_render_contract_tissue_visibility_and_candidate_exports() {
        let output =
            std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut s = GardenLabScenario::init((), 42);
        let capture = |name: &str, s: &GardenLabState| {
            if let Some(dir) = &output {
                let o = s.plants.observe();
                let state = serde_json::json!({"seed":o.seed,"simulation_seconds":o.tick,
                    "configuration":format!("{:?}",o.config),"profile":format!("{:?}",s.grass.traits),
                    "observation":format!("{:?}",o),"plan":format!("{:?}",s.plan),
                    "tissues":o.tissues.iter().map(|t| serde_json::json!({
                        "id":t.id,"role":format!("{:?}",t.role),"health":t.health,
                        "shade_ticks":t.shade_ticks,"shortage_ticks":t.shortage_ticks
                    })).collect::<Vec<_>>(),
                    "preview_only":true});
                std::fs::write(
                    dir.join(format!("{name}-state.json")),
                    serde_json::to_vec_pretty(&state).unwrap(),
                )
                .unwrap();
            }
            let frame = GardenLabScenario::render_frame(s);
            for (w, h) in [(1280.0, 720.0), (800.0, 480.0)] {
                let viewport = Viewport::new(w, h);
                let pixels = raster(&frame, viewport);
                let green = pixels
                    .as_slice()
                    .iter()
                    .filter(|p| p.g > 180 && p.r < 110 && p.b < 130)
                    .count();
                if name == "growth" || name == "regrowth" {
                    assert!(green > 20, "{name} {w}x{h}: {green} green pixels");
                }
                if name == "cut" {
                    assert_eq!(green, 0);
                }
                let count = |f: fn(&slint::Rgb8Pixel) -> bool| {
                    pixels.as_slice().iter().filter(|p| f(p)).count()
                };
                match name {
                    "growth" => {
                        assert!(
                            count(|p| p.r > 160 && p.g > 190 && p.b > 230) > 20,
                            "roots/runners invisible"
                        );
                        assert!(
                            count(|p| p.r < 110 && p.g > 160 && p.b > 230) > 20,
                            "connections invisible"
                        );
                    }
                    "stressed" => assert!(
                        count(|p| p.r > 220 && p.g > 130 && p.g < 190 && p.b < 70) > 20,
                        "stress invisible"
                    ),
                    "dead" => assert!(
                        count(|p| p.r > 115
                            && p.r < 145
                            && p.g > 90
                            && p.g < 115
                            && p.b > 90
                            && p.b < 115)
                            > 20,
                        "death invisible"
                    ),
                    _ => {}
                }
                let export = svg(&frame, viewport);
                assert!(!export.contains("NaN"));
                if name == "growth" {
                    assert!(
                        export.contains("#40ff4d"),
                        "vector shoot fill absent: {export}"
                    );
                }
                if let Some(dir) = &output {
                    let stem = format!("{name}-{}x{}", w as u32, h as u32);
                    write_png(&dir.join(format!("{stem}-raster.png")), &pixels);
                    std::fs::write(dir.join(format!("{stem}-vector.svg")), export).unwrap();
                }
            }
        };
        for _ in 0..10 {
            s.tick();
        }
        capture("growth", &s);
        s.command(Command::Shade);
        let physiology = engine_core::plants::grass::physiology();
        let shade_started = s.plants.observe().tick;
        let damage_ticks = 100u64.div_ceil(u64::from(physiology.damage_per_tick));
        let deadline = shade_started + u64::from(physiology.grace_ticks) + damage_ticks + 2;
        // Capture actual damage while the same shaded shoot is still alive.
        // The shared minute-scale grace period must not turn this into a
        // healthy or already-dead picture with a misleading label.
        let stressed_shoot = loop {
            let o = s.plants.observe();
            if let Some(t) = o.tissues.iter().find(|t| {
                t.role == engine_core::plants::Role::Shoot
                    && t.shade_ticks > physiology.grace_ticks
                    && t.health > 0
                    && t.health < 100
            }) {
                break t.id;
            }
            assert!(
                o.tick < deadline,
                "no living damaged shoot before {deadline}"
            );
            s.tick();
        };
        let stressed_tick = s.plants.observe().tick;
        capture("stressed", &s);
        loop {
            let o = s.plants.observe();
            let shoot = o
                .tissues
                .iter()
                .find(|t| t.id == stressed_shoot)
                .expect("the stressed shoot must remain observable through death");
            if shoot.health == 0 {
                break;
            }
            assert!(o.tick < deadline, "shaded shoot survived beyond {deadline}");
            s.tick();
        }
        println!(
            "Garden render seed=42 shade-start={shade_started} stressed={stressed_tick} dead={} grace={} damage={}",
            s.plants.observe().tick,
            physiology.grace_ticks,
            physiology.damage_per_tick
        );
        capture("dead", &s);
        s.command(Command::Reset);
        for _ in 0..10 {
            s.tick();
        }
        s.command(Command::Cut);
        capture("cut", &s);
        s.tick();
        capture("regrowth", &s);
        s.command(Command::Reset);
        for tick in 1..=480 {
            s.tick();
            if [2, 60, 120, 186, 240, 241, 300, 360, 403, 480].contains(&tick) {
                capture(&format!("maturation-{tick}"), &s);
            }
            if tick == 240 {
                s.command(Command::Cut);
                capture("maturation-240-cut", &s);
            }
        }
    }
    #[test]
    fn garden_render_contract_tree_bed_draws_wood_needles_bids_grass_cones_and_seeds() {
        let output =
            std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir).unwrap();
        }
        let near = |p: &slint::Rgb8Pixel, c: [u8; 3]| {
            (i16::from(p.r) - i16::from(c[0])).abs() < 12
                && (i16::from(p.g) - i16::from(c[1])).abs() < 12
                && (i16::from(p.b) - i16::from(c[2])).abs() < 12
        };
        // Wood, needles, blades, winning bids, cones and seeds, at both
        // viewports.
        let capture = |name: &str, s: &GardenLabState| -> Vec<[usize; 6]> {
            let frame = GardenLabScenario::render_frame(s);
            assert!(frame.layers.iter().flat_map(|l| &l.primitives).any(|p| matches!(
                p,
                engine_common::RenderPrimitive::Text(t) if t.text.starts_with("GARDEN LAB TREE BED")
            )));
            let mut counts = Vec::new();
            for (w, h) in [(1280.0, 720.0), (800.0, 480.0)] {
                let viewport = Viewport::new(w, h);
                let pixels = raster(&frame, viewport);
                let count = |c: [u8; 3]| pixels.as_slice().iter().filter(|p| near(p, c)).count();
                counts.push([
                    count([140, 92, 51]),
                    count([26, 179, 89]),
                    count([64, 255, 77]),
                    count([255, 230, 51]),
                    count([166, 77, 31]),
                    count([230, 199, 128]),
                ]);
                let export = svg(&frame, viewport);
                assert!(!export.contains("NaN"));
                assert!(export.contains("#8c5c33"), "vector wood fill absent");
                if let Some(dir) = &output {
                    let stem = format!("tree-{name}-{}x{}", w as u32, h as u32);
                    write_png(&dir.join(format!("{stem}-raster.png")), &pixels);
                    std::fs::write(dir.join(format!("{stem}-vector.svg")), &export).unwrap();
                }
            }
            if let Some(dir) = &output {
                let bed = s.shown_tree_bed().unwrap();
                let state = serde_json::json!({"simulation_seconds":bed.plants.observe().tick,
                    "tree":bed.tree_summary(),"grove":bed.grove_summary(),
                    "grass":bed.grass_summary(),"bids":bed.bid_summary(),
                    "preview_only":true});
                std::fs::write(
                    dir.join(format!("tree-{name}-state.json")),
                    serde_json::to_vec_pretty(&state).unwrap(),
                )
                .unwrap();
            }
            counts
        };
        let mut s = GardenLabScenario::init((), 42);
        s.command(Command::TreeBed);
        let run = |s: &mut GardenLabState, until: u64| {
            let bed = s.tree_bed.as_mut().unwrap();
            while bed.plants.observe().tick < until {
                bed.tick();
            }
        };
        run(&mut s, 200);
        // While it grows, some bids win every decision and show yellow.
        for [wood, needles, blades, won, ..] in capture("growing", &s) {
            assert!(wood > 200, "wood invisible: {wood}");
            assert!(needles > 20, "needles invisible: {needles}");
            assert!(blades > 20, "blades invisible: {blades}");
            assert!(won > 5, "winning bids invisible: {won}");
        }
        s.command(Command::Bids);
        for [.., won, _, _] in capture("bids-off", &s) {
            assert_eq!(won, 0, "bids drawn while off");
        }
        s.command(Command::Bids);
        run(&mut s, 600);
        let full = capture("grown", &s);
        s.command(Command::CutBranch);
        let cut = capture("cut", &s);
        for ([wood, needles, ..], [cut_wood, cut_needles, ..]) in full.into_iter().zip(cut) {
            assert!(cut_wood < wood && cut_needles < needles);
        }
        run(&mut s, 800);
        capture("stub", &s);
        // Planted fresh, at tick 362 the grown tree hangs a ripe cone and a
        // young one below its lowest branches, and its first seed lies under
        // the crown.
        s.command(Command::PlantTree);
        run(&mut s, 362);
        let cones = capture("cones", &s);
        for &[.., cone, seed] in &cones {
            assert!(cone > 20, "cones invisible: {cone}");
            assert!(seed > 5, "seeds invisible: {seed}");
        }
        // By tick 1000 its seeds beyond the crown have grown into young trees.
        run(&mut s, 1000);
        for ([wood, ..], [young, ..]) in cones.into_iter().zip(capture("seedlings", &s)) {
            assert!(young > wood, "young trees invisible: {young} after {wood}");
        }
        // A seed planted in the grass at tick 100 has sprouted between its
        // blades by tick 110, and stays a sapling.
        s.command(Command::PlantTree);
        run(&mut s, 100);
        s.command(Command::PlantSeedling);
        run(&mut s, 110);
        for [wood, needles, blades, ..] in capture("seedling-in-grass", &s) {
            assert!(wood > 200 && needles > 20 && blades > 20);
        }
        run(&mut s, 600);
        capture("sapling-in-grass", &s);
    }
    /// The pixels set in `after` with none set in `before` within `r` pixels
    /// of them, in images `width` pixels wide.
    fn far_from(after: &[bool], before: &[bool], width: usize, r: usize) -> usize {
        let height = after.len() / width;
        (0..after.len())
            .filter(|&i| {
                let (x, y) = (i % width, i / width);
                after[i]
                    && !(y.saturating_sub(r)..(y + r + 1).min(height)).any(|v| {
                        (x.saturating_sub(r)..(x + r + 1).min(width)).any(|u| before[v * width + u])
                    })
            })
            .count()
    }
    #[test]
    fn garden_render_contract_tree_bed_physical_wood_bends_breaks_falls_and_dies_standing() {
        let output =
            std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir).unwrap();
        }
        let near = |p: &slint::Rgb8Pixel, c: [u8; 3]| {
            (i16::from(p.r) - i16::from(c[0])).abs() < 12
                && (i16::from(p.g) - i16::from(c[1])).abs() < 12
                && (i16::from(p.b) - i16::from(c[2])).abs() < 12
        };
        // Living wood, grey dead wood and snow, at both viewports.
        let capture = |name: &str, s: &GardenLabState| -> Vec<[usize; 3]> {
            let frame = GardenLabScenario::render_frame(s);
            let mut counts = Vec::new();
            for (w, h) in [(1280.0, 720.0), (800.0, 480.0)] {
                let viewport = Viewport::new(w, h);
                let pixels = raster(&frame, viewport);
                let count = |c: [u8; 3]| pixels.as_slice().iter().filter(|p| near(p, c)).count();
                counts.push([
                    count([140, 92, 51]),
                    count([128, 102, 102]),
                    count([224, 240, 255]),
                ]);
                let export = svg(&frame, viewport);
                assert!(!export.contains("NaN"));
                if let Some(dir) = &output {
                    let stem = format!("tree-{name}-{}x{}", w as u32, h as u32);
                    write_png(&dir.join(format!("{stem}-raster.png")), &pixels);
                    std::fs::write(dir.join(format!("{stem}-vector.svg")), &export).unwrap();
                }
            }
            if let Some(dir) = &output {
                let bed = s.shown_tree_bed().unwrap();
                let state = serde_json::json!({"simulation_seconds":bed.plants.observe().tick,
                    "tree":bed.tree_summary(),"wood":bed.wood_summary(),"preview_only":true});
                std::fs::write(
                    dir.join(format!("tree-{name}-state.json")),
                    serde_json::to_vec_pretty(&state).unwrap(),
                )
                .unwrap();
            }
            counts
        };
        let mut s = GardenLabScenario::init((), 42);
        s.command(Command::TreeBed);
        let bed = s.tree_bed.as_mut().unwrap();
        while bed.plants.observe().tick < 600 {
            bed.tick();
        }
        // Each displayed update moves the bodies a step, and two at 16x.
        let step = |s: &mut GardenLabState, seconds: f32| {
            for _ in 0..(seconds * 60.0).round() as u32 {
                s.advance(std::time::Duration::from_secs_f32(1.0 / 60.0));
            }
        };
        // The tree grows on at the bed's speed while its wood hangs.
        s.command(Command::PhysicalWood);
        step(&mut s, 8.0);
        let settled = capture("wood-settled", &s);
        // Heavy snow bends the lowest branch toward the grass nearly to
        // breaking as it builds up, which at 16x takes half a second, and
        // breaks it away at the trunk before it has.
        s.command(Command::HeavySnow);
        step(&mut s, 0.3);
        assert_eq!(s.shown_tree_bed().unwrap().wood.breaks, 0);
        let laden = capture("wood-heavy-snow", &s);
        step(&mut s, 3.0);
        let bed = s.shown_tree_bed().unwrap();
        assert_eq!(bed.wood.breaks, 1);
        // The branch lies on the dirt and lives on what it took with it.
        let lying = bed.fallen();
        assert_eq!(lying.len(), 1);
        assert_eq!((lying[0].segments, lying[0].living), (6, lying[0].tissues));
        let fallen = capture("wood-fallen", &s);
        // Without water, the conifer dies at the bed's fastest and stands as
        // dead wood.
        s.command(Command::Water);
        s.command(Command::Faster);
        s.command(Command::Faster);
        let standing = |s: &GardenLabState| {
            let bed = s.shown_tree_bed().unwrap();
            bed.grove
                .trees
                .iter()
                .any(|t| t.origin == scenario_garden_lab::TREE_ORIGIN)
        };
        let mut seconds = 0;
        while standing(&s) {
            step(&mut s, 1.0);
            seconds += 1;
            assert!(seconds < 20, "the conifer outlived the drought");
        }
        step(&mut s, 2.0);
        let bed = s.shown_tree_bed().unwrap();
        assert!(bed.wood.living.is_empty() && bed.wood.dead.len() > 40);
        assert_eq!(bed.wood.breaks, 1);
        let died = capture("wood-dead-tree", &s);
        for (((settled, laden), fallen), died) in
            settled.into_iter().zip(laden).zip(fallen).zip(died)
        {
            let [wood, dead, _] = settled;
            assert!(laden[2] > 50, "snow invisible: {laden:?}");
            assert!(fallen[2] > 50, "snow lost: {fallen:?}");
            // The branch on the dirt is drawn living, not grey.
            assert!(fallen[1] < dead + 100, "fallen wood grey: {fallen:?}");
            assert!(died[1] > 4 * fallen[1], "the dead tree invisible: {died:?}");
            assert!(died[0] < wood / 10, "living wood left: {died:?}");
        }
    }
    #[test]
    fn garden_render_contract_tree_bed_living_wood_catches_a_cut_branch_and_breaks_under_two() {
        let output =
            std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir).unwrap();
        }
        let near = |p: &slint::Rgb8Pixel, c: [u8; 3]| {
            (i16::from(p.r) - i16::from(c[0])).abs() < 12
                && (i16::from(p.g) - i16::from(c[1])).abs() < 12
                && (i16::from(p.b) - i16::from(c[2])).abs() < 12
        };
        // The pixels that show living tissue, wood or needles or either
        // stressed, at both viewports, with each viewport's width. A name
        // saves the pictures.
        let capture = |name: Option<&str>, s: &GardenLabState| -> Vec<(usize, Vec<bool>)> {
            let frame = GardenLabScenario::render_frame(s);
            let mut found = Vec::new();
            for (w, h) in [(1280u32, 720u32), (800, 480)] {
                let viewport = Viewport::new(w as f32, h as f32);
                let pixels = raster(&frame, viewport);
                let living = pixels.as_slice().iter().map(|p| {
                    [[140, 92, 51], [26, 179, 89], [255, 166, 31]]
                        .iter()
                        .any(|&c| near(p, c))
                });
                found.push((w as usize, living.collect()));
                let export = svg(&frame, viewport);
                assert!(!export.contains("NaN"));
                if let (Some(dir), Some(name)) = (&output, name) {
                    let stem = format!("tree-{name}-{w}x{h}");
                    write_png(&dir.join(format!("{stem}-raster.png")), &pixels);
                    std::fs::write(dir.join(format!("{stem}-vector.svg")), &export).unwrap();
                }
            }
            if let (Some(dir), Some(name)) = (&output, name) {
                let bed = s.shown_tree_bed().unwrap();
                let state = serde_json::json!({"simulation_seconds":bed.plants.observe().tick,
                    "tree":bed.tree_summary(),"wood":bed.wood_summary(),"preview_only":true});
                std::fs::write(
                    dir.join(format!("tree-{name}-state.json")),
                    serde_json::to_vec_pretty(&state).unwrap(),
                )
                .unwrap();
            }
            found
        };
        let mut s = GardenLabScenario::init((), 42);
        s.command(Command::TreeBed);
        let bed = s.tree_bed.as_mut().unwrap();
        while bed.plants.observe().tick < 600 {
            bed.tick();
        }
        // With the bed paused, each step moves the bodies and holds the
        // trees' clock, so the cut branches do not grow back meanwhile, and
        // the wood cut away lives on where it lies.
        s.command(Command::PhysicalWood);
        s.command(Command::Pause);
        let step = |s: &mut GardenLabState, seconds: f32| {
            for _ in 0..(seconds * 60.0).round() as u32 {
                s.command(Command::Step);
            }
        };
        let cut = |s: &mut GardenLabState, cell: [i32; 2]| {
            let bed = s.tree_bed.as_mut().unwrap();
            bed.selected = bed
                .plants
                .observe()
                .tissues
                .iter()
                .position(|t| t.cell == cell)
                .unwrap();
            s.command(Command::CutBranch);
        };
        // The segments of each branch that lives on after it was cut or broke.
        let lying = |s: &GardenLabState| {
            let fallen = s.shown_tree_bed().unwrap().fallen();
            assert!(fallen.iter().all(|f| f.living == f.tissues), "{fallen:?}");
            fallen.iter().map(|f| f.segments).collect::<Vec<_>>()
        };
        step(&mut s, 6.0);
        let whole = capture(None, &s);
        // The third tier's branch on the grass's side, cut away, lands on
        // the second tier's and lies there.
        cut(&mut s, [13, 14]);
        step(&mut s, 8.0);
        let bed = s.shown_tree_bed().unwrap();
        assert_eq!((bed.wood.dead.len(), bed.wood.breaks), (4, 0));
        assert_eq!(lying(&s), [4]);
        let caught = capture(Some("wood-caught"), &s);
        // The second tier's branch, cut away in turn, drops with it onto
        // the lowest branch, which breaks, and all three lie on the dirt.
        cut(&mut s, [13, 12]);
        step(&mut s, 10.0);
        let bed = s.shown_tree_bed().unwrap();
        assert_eq!((bed.wood.dead.len(), bed.wood.breaks), (15, 1));
        assert_eq!(bed.plants.observe().tick, 600);
        assert_eq!(lying(&s), [4, 5, 6]);
        let broken = capture(Some("wood-broke-under"), &s);
        // Living tissue shows where the cut wood lies, away from all that
        // was drawn before the cuts.
        for (((width, whole), (_, caught)), (_, broken)) in whole.iter().zip(&caught).zip(&broken) {
            let caught = far_from(caught, whole, *width, 3);
            let broken = far_from(broken, whole, *width, 3);
            assert!(caught > 150, "caught wood invisible: {caught}");
            // Three branches on the dirt show more than one caught on the
            // branch below it.
            assert!(broken > caught + 500, "{broken} after {caught}");
        }
    }
    #[test]
    fn garden_render_contract_tree_bed_roots_hold_a_tree_in_a_gale_until_they_are_cut() {
        let output =
            std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir).unwrap();
        }
        let near = |p: &slint::Rgb8Pixel, c: [u8; 3]| {
            (i16::from(p.r) - i16::from(c[0])).abs() < 12
                && (i16::from(p.g) - i16::from(c[1])).abs() < 12
                && (i16::from(p.b) - i16::from(c[2])).abs() < 12
        };
        // Grey dead wood and roots, at both viewports.
        let capture = |name: &str, s: &GardenLabState| -> Vec<usize> {
            let frame = GardenLabScenario::render_frame(s);
            let mut found = Vec::new();
            for (w, h) in [(1280u32, 720u32), (800, 480)] {
                let viewport = Viewport::new(w as f32, h as f32);
                let pixels = raster(&frame, viewport);
                found.push(
                    pixels
                        .as_slice()
                        .iter()
                        .filter(|p| near(p, [128, 102, 102]))
                        .count(),
                );
                let export = svg(&frame, viewport);
                assert!(!export.contains("NaN"));
                if let Some(dir) = &output {
                    let stem = format!("tree-{name}-{w}x{h}");
                    write_png(&dir.join(format!("{stem}-raster.png")), &pixels);
                    std::fs::write(dir.join(format!("{stem}-vector.svg")), &export).unwrap();
                }
            }
            if let Some(dir) = &output {
                let bed = s.shown_tree_bed().unwrap();
                let state = serde_json::json!({"simulation_seconds":bed.plants.observe().tick,
                    "tree":bed.tree_summary(),"wood":bed.wood_summary(),
                    "roots":bed.roots_summary(),"preview_only":true});
                std::fs::write(
                    dir.join(format!("tree-{name}-state.json")),
                    serde_json::to_vec_pretty(&state).unwrap(),
                )
                .unwrap();
            }
            found
        };
        let mut s = GardenLabScenario::init((), 42);
        s.command(Command::TreeBed);
        let bed = s.tree_bed.as_mut().unwrap();
        while bed.plants.observe().tick < 600 {
            bed.tick();
        }
        // With the bed paused, each step moves the bodies and holds the
        // trees' clock, so the cut roots do not grow back meanwhile.
        s.command(Command::PhysicalWood);
        s.command(Command::Pause);
        let step = |s: &mut GardenLabState, seconds: f32| {
            for _ in 0..(seconds * 60.0).round() as u32 {
                s.command(Command::Step);
            }
        };
        let cut = |s: &mut GardenLabState, cell: [i32; 2]| {
            let bed = s.tree_bed.as_mut().unwrap();
            bed.selected = bed
                .plants
                .observe()
                .tissues
                .iter()
                .position(|t| t.cell == cell)
                .unwrap();
            s.command(Command::CutBranch);
        };
        let gale = |s: &mut GardenLabState| {
            s.command(Command::Wind);
            s.command(Command::Wind);
        };
        // The conifer's anchors, and all the trees'.
        let anchors = |s: &GardenLabState| {
            let bed = s.shown_tree_bed().unwrap();
            let plate = &bed.wood.plates[&1];
            let anchors = bed.anchors();
            let own = anchors
                .iter()
                .filter(|a| plate.anchors.contains_key(&a.tissue));
            (own.count(), anchors.len())
        };
        step(&mut s, 6.0);
        // On all its roots the conifer leans into the gale and holds, beside
        // the young trees from its seeds.
        gale(&mut s);
        step(&mut s, 12.0);
        assert_eq!(anchors(&s), (28, 41));
        let bed = s.shown_tree_bed().unwrap();
        assert_eq!(
            (bed.wood.pulls, bed.wood.uprooted, bed.wood.breaks),
            (0, 0, 0)
        );
        assert!(bed.roots_summary().contains("| wind gale |"));
        let held = capture("roots-gale", &s);
        // In the calm its two side roots are cut, with all that grew from
        // them. The gale then pulls the roots it has left out of the dirt,
        // and it falls toward the grass and dies there.
        s.command(Command::Wind);
        step(&mut s, 6.0);
        cut(&mut s, [13, 7]);
        cut(&mut s, [11, 7]);
        assert_eq!(anchors(&s), (15, 28));
        gale(&mut s);
        step(&mut s, 14.0);
        // The young trees stand, all 26 segments of their wood living.
        let bed = s.shown_tree_bed().unwrap();
        assert_eq!((bed.wood.pulls, bed.wood.uprooted), (15, 1));
        assert!(!bed.wood.plates.contains_key(&1));
        assert_eq!((bed.wood.living.len(), bed.wood.dead.len()), (26, 54));
        assert_eq!(bed.plants.observe().tick, 600);
        let down = capture("roots-uprooted", &s);
        for (held, down) in held.into_iter().zip(down) {
            assert!(down > held + 1000, "the fallen tree invisible: {down}");
        }
    }
    #[test]
    fn garden_render_contract_tree_bed_a_root_ball_cut_loose_tips_into_its_trench_in_a_gale() {
        let output =
            std::env::var_os("SPACEWARS_GARDEN_RENDER_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir).unwrap();
        }
        let near = |p: &slint::Rgb8Pixel, c: [u8; 3]| {
            (i16::from(p.r) - i16::from(c[0])).abs() < 12
                && (i16::from(p.g) - i16::from(c[1])).abs() < 12
                && (i16::from(p.b) - i16::from(c[2])).abs() < 12
        };
        // The dirt's brown and grey dead wood, at both viewports.
        let capture = |name: &str, s: &GardenLabState| -> Vec<[usize; 2]> {
            let frame = GardenLabScenario::render_frame(s);
            let mut found = Vec::new();
            for (w, h) in [(1280u32, 720u32), (800, 480)] {
                let viewport = Viewport::new(w as f32, h as f32);
                let pixels = raster(&frame, viewport);
                let count = |c: [u8; 3]| pixels.as_slice().iter().filter(|p| near(p, c)).count();
                found.push([count([71, 48, 26]), count([128, 102, 102])]);
                let export = svg(&frame, viewport);
                assert!(!export.contains("NaN"));
                if let Some(dir) = &output {
                    let stem = format!("tree-{name}-{w}x{h}");
                    write_png(&dir.join(format!("{stem}-raster.png")), &pixels);
                    std::fs::write(dir.join(format!("{stem}-vector.svg")), &export).unwrap();
                }
            }
            if let Some(dir) = &output {
                let bed = s.shown_tree_bed().unwrap();
                let state = serde_json::json!({"simulation_seconds":bed.plants.observe().tick,
                    "tree":bed.tree_summary(),"wood":bed.wood_summary(),
                    "roots":bed.roots_summary(),"dirt":bed.dirt_summary(),"preview_only":true});
                std::fs::write(
                    dir.join(format!("tree-{name}-state.json")),
                    serde_json::to_vec_pretty(&state).unwrap(),
                )
                .unwrap();
            }
            found
        };
        let mut s = GardenLabScenario::init((), 42);
        s.command(Command::TreeBed);
        let bed = s.tree_bed.as_mut().unwrap();
        while bed.plants.observe().tick < 600 {
            bed.tick();
        }
        // With the bed paused, each step moves the bodies and holds the
        // trees' clock.
        s.command(Command::PhysicalWood);
        s.command(Command::Pause);
        let step = |s: &mut GardenLabState, seconds: f32| {
            for _ in 0..(seconds * 60.0).round() as u32 {
                s.command(Command::Step);
            }
        };
        step(&mut s, 8.0);
        let whole = capture("dirt-whole", &s);
        // Trenches beside the conifer's roots, to windward and then to lee,
        // cut its root ball loose, with the anchors of all its roots. The
        // dirt cut loose to windward holds the young trees' roots.
        s.command(Command::Dig);
        s.command(Command::Dig);
        step(&mut s, 4.0);
        let bed = s.shown_tree_bed().unwrap();
        let blocks: Vec<_> = bed.blocks().iter().map(|b| (b.cells, b.anchors)).collect();
        assert_eq!(blocks, [(72, 13), (40, 28)]);
        let loose = capture("dirt-loose", &s);
        // The gale tips it into the trench to lee until it meets the far
        // wall, and the conifer leans on past it, every root still holding.
        s.command(Command::Wind);
        s.command(Command::Wind);
        step(&mut s, 2.95);
        let bed = s.shown_tree_bed().unwrap();
        let ball = bed.blocks()[1];
        assert!(
            (ball.angle + (1.0f32 / 8.0).asin()).abs() < 0.002,
            "{ball:?}"
        );
        assert_eq!((bed.wood.breaks, bed.wood.pulls), (0, 0));
        let tipped = capture("dirt-tipped", &s);
        // The wall stops the ball so short that the conifer pulls its roots
        // out of it and falls dead toward the grass. Its weight off it, the
        // ball rights itself as the gale blows on.
        step(&mut s, 9.05);
        let bed = s.shown_tree_bed().unwrap();
        assert_eq!((bed.wood.pulls, bed.wood.uprooted), (28, 1));
        let ball = bed.blocks()[1];
        assert!(ball.angle.to_degrees().abs() < 0.01, "{ball:?}");
        assert_eq!(bed.plants.observe().tick, 600);
        let uprooted = capture("dirt-uprooted", &s);
        for (((whole, loose), tipped), uprooted) in
            whole.into_iter().zip(loose).zip(tipped).zip(uprooted)
        {
            // The trenches show sixteen cells less dirt.
            assert!(loose[0] < whole[0] * 96 / 100, "{loose:?} after {whole:?}");
            assert!(loose[0] > whole[0] * 90 / 100, "{loose:?} after {whole:?}");
            // The fallen tree lies grey.
            assert!(
                uprooted[1] > tipped[1] + 1000,
                "{uprooted:?} after {tipped:?}"
            );
        }
    }
}
