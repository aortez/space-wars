//! Read-only gameplay readouts. The client owns pixel layout; none of these
//! presentation choices affect control, physics, or bot observations.

use super::*;
use engine_rapier::spaceling::grip::GripMotion;

#[derive(Debug, Clone, PartialEq)]
pub struct HudMeter {
    pub label: &'static str,
    pub fraction: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HudPrompt {
    pub title: String,
    pub detail: String,
    pub progress: Option<f32>,
    pub warning: bool,
}

impl HudPrompt {
    fn new(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            progress: None,
            warning: false,
        }
    }
    fn warning(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            warning: true,
            ..Self::new(title, detail)
        }
    }
    fn progress(mut self, progress: f32) -> Self {
        self.progress = Some(progress.clamp(0.0, 1.0));
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerHud {
    pub player: usize,
    pub color: RenderColor,
    /// 1-based side number in team matches; `None` in 1v1 and free-for-all.
    pub side: Option<u8>,
    /// Original eliminated seat index when this HUD is spectating `player`.
    pub spectating_for: Option<usize>,
    pub mode: &'static str,
    pub health: HudMeter,
    pub resource: Option<HudMeter>,
    pub rounds_loaded: Option<u8>,
    pub note: String,
    pub base: Option<String>,
    pub base_integrity: Option<f32>,
    pub stores: Option<crate::bases::stores::BaseStores>,
    pub production: Option<String>,
    pub production_detail: Option<String>,
    pub prompt: Option<HudPrompt>,
}

impl SurfaceSortieState {
    pub fn hud_title(&self) -> Option<String> {
        self.match_clock_label().or_else(|| {
            if let Some(surface) = self.surface_comparison {
                return Some(
                    match surface {
                        engine_terrain::TerrainSurface::Blocks => "STEPS",
                        engine_terrain::TerrainSurface::Contour => "SLOPES",
                        engine_terrain::TerrainSurface::Interpolated => "ROUND",
                    }
                    .into(),
                );
            }
            self.generated_case
                .filter(|_| !self.travel_enabled())
                .map(|case| case.profile.label().into())
        })
    }

    /// When `viewer` is eliminated mid-round in a 3- or 4-seat match, selects a
    /// living seat to spectate: a living teammate first, otherwise the leading
    /// living player. Returns `None` while `viewer` is alive or in 2-seat play.
    pub fn spectate_target(&self, viewer: usize) -> Option<usize> {
        if self.player_count() <= 2 || viewer >= self.player_count() {
            return None;
        }
        let alive = |seat: usize| self.pilots[seat].vitals.is_none_or(|v| v.alive());
        if alive(viewer) {
            return None;
        }
        let planet_counts = self.seat_owned_planet_counts();
        let health = |seat: usize| self.pilots[seat].vitals.map_or(0.0_f32, |v| v.health);
        let side_planets = |seat: usize| -> usize {
            let side = self.world.seat_side(seat);
            (0..self.player_count())
                .filter(|&other| self.world.seat_side(other) == side)
                .map(|other| planet_counts[other])
                .sum()
        };
        let living = (0..self.player_count()).filter(|&seat| seat != viewer && alive(seat));
        // Prefer a living teammate first, then the leading living contender.
        living.max_by(|&a, &b| {
            self.world
                .same_side(viewer, a)
                .cmp(&self.world.same_side(viewer, b))
                .then_with(|| side_planets(a).cmp(&side_planets(b)))
                .then_with(|| planet_counts[a].cmp(&planet_counts[b]))
                .then_with(|| health(a).total_cmp(&health(b)))
                .then_with(|| b.cmp(&a))
        })
    }

    pub fn has_teams(&self) -> bool {
        self.world.has_teams()
    }

    pub fn seat_color(&self, seat: usize) -> RenderColor {
        render_color(self.world.seat_color(seat))
    }

    pub fn player_hud_for_viewer(&self, viewer: usize) -> PlayerHud {
        if let Some(target) = self.spectate_target(viewer) {
            let mut hud = self.player_hud(target);
            hud.spectating_for = Some(viewer);
            hud
        } else {
            self.player_hud(viewer)
        }
    }

    fn hostile_turret_locking_seat(&self, player: usize) -> bool {
        let home_lock = (0..self.player_count()).any(|seat| {
            !self.world.same_side(player, seat)
                && self.heavy_launch(seat).is_some_and(|pad| {
                    pad.turret
                        .is_some_and(|t| t.anchored && t.locked_seat == Some(player))
                })
        });
        home_lock
            || self.world.terrain.forward_outposts.iter().any(|outpost| {
                !self.world.same_side(player, outpost.owner)
                    && outpost.turret.as_ref().is_some_and(|t| {
                        t.anchored(&self.world.physics.world)
                            && t.target_locked
                            && t.locked_seat == Some(player)
                    })
            })
    }

    fn hostile_pre_launch_count(&self, player: usize) -> usize {
        (0..self.player_count())
            .filter(|&seat| {
                !self.world.same_side(player, seat)
                    && self
                        .heavy_launch(seat)
                        .is_some_and(|pad| pad.foundry.is_some() && !pad.launch_phase_complete())
            })
            .count()
    }

    pub fn player_hud(&self, player: usize) -> PlayerHud {
        let observation = self.observation(player);
        let ship = &self.world.ships[self.pilots[player].vehicle.0];
        let on_foot = observation.location == PilotLocation::OnFoot;
        let aboard = matches!(observation.location, PilotLocation::Aboard(_));
        let tank = match observation.location {
            PilotLocation::InTank(tank) => Some(tank),
            PilotLocation::Aboard(_) | PilotLocation::OnFoot => None,
        };
        let dead = observation.pilot_vitals.is_some_and(|v| !v.alive());
        let supply = (aboard && !dead).then(|| ship.weapon_supply()).flatten();
        let health = if let Some(tank) = tank.filter(|_| !dead) {
            HudMeter {
                label: "Tank",
                fraction: self.world.physics.tanks.health(tank).unwrap_or(0.0)
                    / crate::tanks::TANK_HEALTH,
            }
        } else if on_foot
            || dead
            || ship.form == ShipForm::EscapePod && observation.pilot_vitals.is_none()
        {
            HudMeter {
                label: "Pilot",
                fraction: observation.pilot_vitals.map_or(1.0, |v| v.health / 100.0),
            }
        } else if ship.form == ShipForm::EscapePod {
            HudMeter {
                label: "Pod hull",
                fraction: ship.life / match_rules::POD_HULL_HEALTH,
            }
        } else {
            HudMeter {
                label: "Hull",
                fraction: ship.life / ship.life_max.max(1.0),
            }
        };
        let resource = if tank.is_some() {
            observation.pilot_vitals.map(|pilot| HudMeter {
                label: "Pilot",
                fraction: pilot.health / 100.0,
            })
        } else if on_foot {
            self.pilots[player]
                .body()
                .and_then(|body| body.jetpack())
                .map(|pack| HudMeter {
                    label: "Jetpack",
                    fraction: pack.charge,
                })
        } else {
            supply.map(|s| HudMeter {
                label: "Energy",
                fraction: s.energy_percent / 100.0,
            })
        };
        let note = if dead {
            "Pilot lost".into()
        } else if let Some((id, cmd)) =
            tank.and_then(|id| Some((id, self.world.physics.tanks.current_command(id)?)))
        {
            let forward = Vec2::X.rotate_radians(observation.angle);
            let speed = observation.motion.relative_velocity.dot(forward);
            let speed = if speed.abs() < 0.05 { 0.0 } else { speed };
            let degrees = cmd.elevation.to_degrees().round();
            let side = if degrees == 90.0 {
                ""
            } else if cmd.facing < 0.0 {
                "L"
            } else {
                "R"
            };
            format!(
                "T{} {side}{degrees:.0}° Pwr {:.0} {speed:+.1}m/s",
                id.number(),
                cmd.power
            )
        } else if aboard && ship.form == ShipForm::EscapePod && observation.pilot_vitals.is_some() {
            format!(
                "Pilot {:.0}% · protected",
                observation.pilot_vitals.unwrap().health
            )
        } else if on_foot
            && let Some(pad) = observation.heavy_launch
            && self.awaiting_scratch_launch(player)
        {
            if pad.turret.is_some_and(|t| t.target_locked) {
                "UNDER ORBITAL RAID · Turret firing".into()
            } else if pad.canopy.is_some_and(|c| c.hit_flash > 0.0)
                || pad.turret.is_some_and(|t| t.hit_flash > 0.0)
            {
                "UNDER ORBITAL RAID · Defenses hit".into()
            } else {
                let defense_tag = match (pad.canopy, pad.turret.filter(|t| t.anchored)) {
                    (Some(c), Some(_)) => {
                        let pct = (c.health / c.max_health.max(1.0) * 100.0).round() as u32;
                        Some(format!("Canopy {pct}% · Turret armed"))
                    }
                    (Some(c), None) => {
                        let pct = (c.health / c.max_health.max(1.0) * 100.0).round() as u32;
                        Some(format!("Canopy {pct}%"))
                    }
                    (None, Some(_)) => Some("Turret armed".into()),
                    (None, None) => None,
                };
                match (pad.rival_in_orbit, defense_tag) {
                    (true, Some(tag)) => format!("RIVAL IN ORBIT · {tag}"),
                    (true, None) => "RIVAL IN ORBIT · Y/T defenses".into(),
                    (false, Some(tag)) => tag,
                    (false, None) => "Launch pad active".into(),
                }
            }
        } else if on_foot
            && let Some(salvage) = self.salvage_observation(player)
            && salvage.cutting
        {
            format!(
                "TORCH-CUTTING · {} ({:.0}%)",
                salvage.target_kind.label(),
                salvage.progress * 100.0
            )
        } else if on_foot
            && let Some(cut) = self.evergreen_cut_observation(player)
            && cut.cutting
        {
            match cut.kind {
                super::evergreen::EvergreenCutKind::PruneBough => {
                    format!("SAWING · pruning bough ({:.0}%)", cut.progress * 100.0)
                }
                super::evergreen::EvergreenCutKind::CrosscutLog => {
                    format!("SAWING · crosscutting log ({:.0}%)", cut.progress * 100.0)
                }
            }
        } else if ship.dead || ship.form == ShipForm::EscapePod {
            "Ship lost".into()
        } else if aboard && ship.form == ShipForm::Ship && self.hostile_turret_locking_seat(player)
        {
            "AA TURRET LOCK · Evade / suppress".into()
        } else if let Some(repair) = self.field_repair_observation(player) {
            if repair.active {
                let pct = (repair.health / repair.max_health.max(1.0) * 100.0).round() as u32;
                if repair.base_boosted {
                    format!(
                        "FIELD REPAIR · {pct}% (+{:.0}%/s · Base)",
                        repair.rate_per_second
                    )
                } else {
                    format!("FIELD REPAIR · {pct}% (+{:.0}%/s)", repair.rate_per_second)
                }
            } else if let Some((kind, badges)) =
                self.foundry_capability_summary(repair.planet, player, repair.kit_loaded)
            {
                format!("{kind} · {badges}")
            } else {
                "Foundry pad · Kit stowed".into()
            }
        } else if on_foot
            && let Some(salvage) = self.salvage_observation(player)
            && (salvage.cutting || salvage.ready_to_cut)
        {
            if salvage.cutting {
                format!(
                    "TORCH-CUTTING · {} ({:.0}%)",
                    salvage.target_kind.label(),
                    salvage.progress * 100.0
                )
            } else {
                format!("Salvage {} · Hold RB / J", salvage.target_kind.label())
            }
        } else if on_foot
            && let Some(cut) = self.evergreen_cut_observation(player)
            && (cut.cutting || cut.ready_to_cut)
        {
            match (cut.cutting, cut.kind) {
                (true, super::evergreen::EvergreenCutKind::PruneBough) => {
                    format!("SAWING · pruning bough ({:.0}%)", cut.progress * 100.0)
                }
                (true, super::evergreen::EvergreenCutKind::CrosscutLog) => {
                    format!("SAWING · crosscutting log ({:.0}%)", cut.progress * 100.0)
                }
                (false, super::evergreen::EvergreenCutKind::PruneBough) => {
                    "Prune bough · Hold RB / J".into()
                }
                (false, super::evergreen::EvergreenCutKind::CrosscutLog) => {
                    "Crosscut log (75 kg fuel) · Hold RB / J".into()
                }
            }
        } else if on_foot
            && self
                .forward_outpost_deploy_observation(player)
                .is_some_and(|d| d.can_deploy)
        {
            "Forward Foundry kit ready".into()
        } else if self.is_grip_trial()
            && let Some(SurfaceHand::Holding { force, motion, .. }) = observation.hand
        {
            format!("{} · {force:.2} kN", motion.label())
        } else if on_foot {
            if let Some(pad) = observation.heavy_launch
                && self.combat_enabled()
                && !pad.launch_phase_complete()
                && pad.rival_in_orbit
            {
                format!(
                    "RIVAL IN ORBIT · Ship {:.0}%",
                    ship.life / ship.life_max.max(1.0) * 100.0
                )
            } else {
                format!("Ship {:.0}%", ship.life / ship.life_max.max(1.0) * 100.0)
            }
        } else if let Some(supply) = supply
            .filter(|s| s.laser_recharging || s.reload_progress.is_some() || s.rounds_loaded < 2)
        {
            if supply.laser_recharging {
                "Laser charging".into()
            } else if let Some(progress) = supply.reload_progress {
                format!(
                    "Reload {:.1}s",
                    (1.0 - progress) * weapons::ROUND_RELOAD_SECONDS
                )
            } else {
                "Reload needs 25%".into()
            }
        } else if aboard && ship.form == ShipForm::Ship && self.hostile_pre_launch_count(player) > 0
        {
            let count = self.hostile_pre_launch_count(player);
            if count == 1 {
                "Rival on surface · Raid pad".into()
            } else {
                format!("{count} rivals on surface · Raid")
            }
        } else if let Some(pool) = &self.world.terrain.loose {
            format!(
                "Dirt {}/{} · {} settled",
                pool.len(),
                pool.config().max_grains,
                pool.deposited_cells()
            )
        } else if self.has_material_ground() {
            let flight = self.flight_observation(player);
            format!("{} {:.0} u/s", flight.label(), flight.relative_speed)
        } else {
            observation.landing.phase.label().into()
        };
        let note = if !dead && observation.carried_seed.is_some() {
            format!("Seed · {note}")
        } else {
            note
        };
        let claim = observation.planet_claim.as_ref();
        let base = claim.and_then(|p| p.base);
        PlayerHud {
            player,
            color: render_color(self.world.players[observation.owner.index()].color),
            side: self
                .world
                .has_teams()
                .then(|| self.world.seat_side(player).index() as u8 + 1),
            spectating_for: None,
            mode: if dead {
                "DEAD"
            } else if on_foot {
                "ON FOOT"
            } else if tank.is_some() {
                "TANK"
            } else if ship.form == ShipForm::EscapePod {
                "POD"
            } else {
                "SHIP"
            },
            health,
            resource,
            rounds_loaded: supply.map(|s| s.rounds_loaded),
            note,
            base: base
                .map(|project| base_label(project, claim.and_then(|p| p.service), self.tick())),
            base_integrity: base.and_then(|p| p.integrity),
            stores: base.and_then(|p| p.stores),
            production: claim.and_then(|p| self.production_label(p.production?, p.base?)),
            production_detail: claim.and_then(|p| self.production_detail(p.production?, p.planet)),
            prompt: self.hud_prompt(player, &observation),
        }
    }

    /// Concise diegetic capability badges for a friendly anchored foundry
    /// (homeworld pad or deployed forward outpost) on `planet`.
    fn foundry_capability_summary(
        &self,
        planet: usize,
        player: usize,
        kit_loaded: bool,
    ) -> Option<(&'static str, String)> {
        if !self.is_planetary_start() || !self.has_anchored_foundry_on(planet, player) {
            return None;
        }
        let owner = self.pilots.get(player)?.owner;
        let base_operational = self
            .base_project(planet)
            .is_some_and(|p| self.base_operational_for(p, owner));
        let base_waiting_minerals = self.base_waiting_for_minerals_for(planet, owner);
        let outpost = self
            .forward_outpost_observations()
            .into_iter()
            .find(|o| o.planet == planet && self.world.same_side(o.owner, player));
        let (has_turret, has_canopy, is_forward) = if let Some(out) = outpost {
            (
                out.turret.is_some_and(|t| t.anchored),
                out.canopy.is_some_and(|c| c.anchored),
                true,
            )
        } else {
            let pad = (0..self.player_count())
                .filter(|&s| {
                    self.world.same_side(s, player)
                        && self
                            .world
                            .terrain
                            .heavy_launch(s)
                            .is_some_and(|h| h.planet == planet)
                })
                .find_map(|s| self.heavy_launch(s));
            (
                pad.is_some_and(|p| p.turret.is_some_and(|t| t.anchored)),
                pad.is_some_and(|p| p.canopy.is_some_and(|c| c.anchored)),
                false,
            )
        };
        let kind = if has_turret && has_canopy {
            "Stronghold"
        } else if is_forward {
            "Outpost"
        } else {
            "Foundry"
        };
        let mut tags: Vec<&'static str> = vec!["2x"];
        if has_turret {
            tags.push("Flak");
        }
        if has_canopy {
            tags.push("Canopy");
        }
        if base_waiting_minerals {
            tags.push("ORE +25");
        } else if base_operational {
            tags.push("Base 12%/s");
        }
        if kit_loaded {
            tags.push("Kit");
        }
        Some((kind, tags.join(" · ")))
    }

    fn forward_outpost_prompt(
        &self,
        player: usize,
        o: &SurfaceSortieObservation,
    ) -> Option<HudPrompt> {
        if let Some(deploy) = self.forward_outpost_deploy_observation(player) {
            if deploy.deploying {
                return Some(
                    HudPrompt::new("Deploying Forward Foundry", "Keep holding RB / J")
                        .progress(deploy.progress),
                );
            }
            if deploy.can_deploy {
                return Some(HudPrompt::new(
                    "DEPLOY FORWARD FOUNDRY",
                    "Hold RB / J for 1.5 s (unpacks kit)",
                ));
            }
            if let Some(reason) = deploy.blocked_reason {
                return Some(HudPrompt::new("Forward Foundry kit", reason));
            }
        }
        let outpost = self
            .forward_outpost_observations()
            .into_iter()
            .find(|out| {
                self.world.same_side(out.owner, player)
                    && (o.pilot_support_planet == Some(out.planet)
                        || o.position.distance_to(out.foundry.position) <= 10.0)
            })?;
        let planet = outpost.planet;
        let f = outpost.foundry;
        if let Some(t) = outpost.turret.filter(|t| !t.anchored) {
            if t.anchoring {
                return Some(
                    HudPrompt::new("Anchoring Defense Turret", "Keep holding RB / J")
                        .progress(t.progress),
                );
            }
            if t.bedrock_ready {
                return Some(HudPrompt::new(
                    "BEDROCK READY · Hold RB / J",
                    "Bolt 130 m anti-air turret onto rock",
                ));
            }
            return Some(HudPrompt::new(
                "Deploy Defense Turret",
                "Carry turret onto solid rock beside outpost",
            ));
        }
        if !f.anchored {
            if f.anchoring {
                return Some(
                    HudPrompt::new("Re-anchoring Forward Foundry", "Keep holding RB / J")
                        .progress(f.progress),
                );
            }
            return Some(HudPrompt::warning(
                "Forward Foundry unbolted",
                "Hold RB / J over solid bedrock",
            ));
        }
        if f.smelting {
            let label = f
                .active_recipe
                .map_or("alloy", super::foundry::FoundryRecipe::short_label);
            return Some(
                HudPrompt::new(format!("Smelting {label}"), "Keep holding RB / J")
                    .progress(f.progress),
            );
        }
        if let Some(recipe) = f.active_recipe {
            if f.ore_ready && f.bed_clear {
                let title = if recipe == super::foundry::FoundryRecipe::MineralIngot {
                    "Smelt +25 base minerals · Hold RB / J".into()
                } else {
                    format!("Smelt {} · Hold RB / J", recipe.short_label())
                };
                return Some(HudPrompt::new(
                    title,
                    "Y / T cycles Turret / Canopy / Minerals",
                ));
            }
            if f.ore_ready && !f.bed_clear {
                return Some(HudPrompt::warning(
                    "Casting bed blocked",
                    "Clear hardware off the hearth",
                ));
            }
            if o.position.distance_to(f.position) <= 10.0 {
                let prefix = if outpost.stronghold {
                    "Stronghold"
                } else {
                    "Forward Foundry"
                };
                let (title, detail) = if recipe == super::foundry::FoundryRecipe::MineralIngot
                    && outpost.base_waiting_minerals
                {
                    (
                        format!("{prefix}: +25 base minerals"),
                        "Base needs minerals · Mine ORE (RT / E) · Y / T cycles",
                    )
                } else {
                    (
                        format!("{prefix}: {}", recipe.short_label()),
                        "Mine golden ORE (RT / E) · Y / T cycles",
                    )
                };
                return Some(HudPrompt::new(title, detail));
            }
        } else if o.position.distance_to(f.position) <= 10.0 {
            let kit_loaded = self
                .pilots
                .get(player)
                .is_some_and(|p| p.outpost_kit_loaded);
            let title = if outpost.stronghold {
                "Stronghold operational"
            } else {
                "Forward Foundry operational"
            };
            let detail = self
                .foundry_capability_summary(planet, player, kit_loaded)
                .map_or_else(
                    || "2x rebuild · Field repair · Y / T cycles".into(),
                    |(_, badges)| format!("{badges} · Y / T cycles"),
                );
            return Some(HudPrompt::new(title, detail));
        }
        None
    }

    fn hud_prompt(&self, player: usize, o: &SurfaceSortieObservation) -> Option<HudPrompt> {
        if let Some(message) = self.match_result_message() {
            let (title, detail) = message.split_once(" / ").unwrap_or((&message, ""));
            return Some(HudPrompt::new(title, detail));
        }
        if !o.controls_armed {
            return Some(HudPrompt::new(
                "Release controls",
                if matches!(o.location, PilotLocation::InTank(_)) {
                    "Then drive or aim"
                } else {
                    "Then continue in the new body"
                },
            ));
        }
        if let Some(heat) = o.solar.filter(|h| h.intensity > 0.0) {
            return Some(HudPrompt::warning(
                "Solar heat",
                format!(
                    "Leave the sun: -{:.0}% hull/s",
                    heat.damage_percent_per_second
                ),
            ));
        }
        if matches!(o.location, PilotLocation::Aboard(_))
            && self.world.ships[self.pilots[player].vehicle.0].form == ShipForm::Ship
            && self.hostile_turret_locking_seat(player)
        {
            return Some(HudPrompt::warning(
                "AA TURRET LOCK",
                "Enemy flak tracking · Jink or destroy turret",
            ));
        }
        if let Some(v) = o.pilot_vitals.filter(|v| v.protected_until_tick > o.tick) {
            return Some(HudPrompt::new(
                "Ejection protection",
                format!(
                    "{:.1}s remaining",
                    (v.protected_until_tick - o.tick) as f32 / 60.0
                ),
            ));
        }
        let transfer_key = if player == 0 { "B / X" } else { "B / Num 2" };
        let pilot = &self.pilots[player];
        let ship = &self.world.ships[pilot.vehicle.0];
        // The parked ship can be lost while the pilot drives. Its rebuild
        // status and the last failed exit say nothing about the hatch now.
        if matches!(o.location, PilotLocation::InTank(_)) {
            // A terrain edit may block the press and finish reindexing all
            // in one step. Explain the refusal until the button comes up.
            if pilot.interact_was_held && o.last_transfer == TransferResult::ExitBlocked {
                return Some(HudPrompt::warning("Exit blocked", "Release and try again"));
            }
            return Some(match self.transfer_readiness(player) {
                TransferResult::TankNotSettled => HudPrompt::new("Tank moving", "Brake to get out"),
                TransferResult::ExitBlocked => {
                    HudPrompt::warning("Exit blocked", "Find clear ground")
                }
                _ if ship.dead => {
                    let title = match ship.form {
                        ShipForm::Ship => "Parked ship lost",
                        ShipForm::EscapePod => "Parked pod lost",
                    };
                    HudPrompt::warning(title, format!("{transfer_key} to get out"))
                }
                _ => HudPrompt::new(
                    "In your tank",
                    if player == 0 {
                        "RB / J aim · B / X exit"
                    } else {
                        "RB / PgDn aim · B / Num 2 exit"
                    },
                ),
            });
        }
        if pilot.tank_boarding.is_some() {
            return Some(HudPrompt::new("Tank braking", "Stand still at its hatch"));
        }
        if let Some(recovery) = &o.recovery {
            if recovery.scuttle_progress > 0.0 {
                return Some(
                    HudPrompt::warning("Scuttling ship", "Release to cancel")
                        .progress(recovery.scuttle_progress),
                );
            }
            if let Some(righting) =
                pilot.pod_righting_observation(&self.world.physics, ship, &o.landing)
            {
                if righting.remaining_seconds > 0.0 {
                    return Some(HudPrompt::new("Pod recovery lift", "Turn upright"));
                }
                if righting.eligible {
                    return Some(HudPrompt::new("Tipped pod", "Brake + thrust to lift"));
                }
            }
            if let Some(salvage) = self.salvage_observation(player)
                && salvage.cutting
            {
                return Some(
                    HudPrompt::new(
                        format!("Torch-cutting {}", salvage.target_kind.label()),
                        format!(
                            "Keep holding RB / J · yields {:.0} kg foundry alloy",
                            salvage.yield_mass * 1000.0
                        ),
                    )
                    .progress(salvage.progress),
                );
            }
            if let Some(cut) = self.evergreen_cut_observation(player)
                && cut.cutting
            {
                let (title, detail) = match cut.kind {
                    super::evergreen::EvergreenCutKind::PruneBough => (
                        "Pruning evergreen bough",
                        "Keep holding RB / J · drops 150 kg log (tree regrows)",
                    ),
                    super::evergreen::EvergreenCutKind::CrosscutLog => (
                        "Crosscutting timber log",
                        "Keep holding RB / J · yields 75 kg rocket fuel block",
                    ),
                };
                return Some(HudPrompt::new(title, detail).progress(cut.progress));
            }
            if let Some(prompt) = recovery_prompt(recovery) {
                return Some(prompt);
            }
        }
        if o.location == PilotLocation::OnFoot
            && let Some(claim) = &o.planet_claim
            && let Some(prompt) = active_claim_prompt(player, claim, pilot.input.claim_held, true)
        {
            return Some(prompt);
        }
        if let Some(prompt) = self.hand_prompt(player, o) {
            return Some(prompt);
        }
        // Use the same choice of hatch and the same checks as the next press.
        let boarding = (o.location == PilotLocation::OnFoot).then(|| self.transfer_target(player));
        // Feedback for an attempted action expires after three simulated
        // seconds (and freezes while paused). Unlike ongoing rebuild warnings,
        // old transfer errors must not permanently mask capture or flight.
        let transfer = pilot
            .last_transfer_tick
            .filter(|tick| o.tick.saturating_sub(*tick) < 180)
            .filter(|_| !matches!(boarding, Some((_, TransferResult::Ready))))
            .and_then(|_| match o.last_transfer {
                TransferResult::ExitBlocked
                    if o.landing.phase == LandingPhase::Landed
                        && (pilot.interact_was_held
                            || self.ship_readiness(player) == TransferResult::ExitBlocked) =>
                {
                    Some(HudPrompt::warning(
                        "Exit blocked",
                        "Clear the hatch to retry",
                    ))
                }
                TransferResult::TooFar => match boarding {
                    Some((tank, TransferResult::TooFar)) => Some(HudPrompt::new(
                        "Too far to board",
                        if tank.is_some() {
                            "Return to your tank's hatch"
                        } else {
                            "Return to your ship's hatch"
                        },
                    )),
                    _ => None,
                },
                TransferResult::ShipNotSettled if o.landing.phase != LandingPhase::Landed => Some(
                    HudPrompt::new("Not landed yet", "Land and settle before transfer"),
                ),
                TransferResult::VehicleUnavailable if o.recovery.is_none() => Some(
                    HudPrompt::warning("Vehicle lost", "Restart this experiment"),
                ),
                TransferResult::BoardingTimedOut => Some(HudPrompt::warning(
                    "Boarding timed out",
                    "Settle at a hatch to retry",
                )),
                TransferResult::TankLost => {
                    Some(HudPrompt::warning("Tank lost", "It was destroyed"))
                }
                _ => None,
            });
        if transfer.is_some() {
            return transfer;
        }
        if let Some((tank, readiness)) = boarding {
            if let Some(salvage) = self.salvage_observation(player)
                && salvage.cutting
            {
                return Some(
                    HudPrompt::new(
                        format!("Torch-cutting {}", salvage.target_kind.label()),
                        format!(
                            "Keep holding RB / J · yields {:.0} kg foundry alloy",
                            salvage.yield_mass * 1000.0
                        ),
                    )
                    .progress(salvage.progress),
                );
            }
            if let Some(cut) = self.evergreen_cut_observation(player)
                && cut.cutting
            {
                let (title, detail) = match cut.kind {
                    super::evergreen::EvergreenCutKind::PruneBough => (
                        "Pruning evergreen bough",
                        "Keep holding RB / J · drops 150 kg log (tree regrows)",
                    ),
                    super::evergreen::EvergreenCutKind::CrosscutLog => (
                        "Crosscutting timber log",
                        "Keep holding RB / J · yields 75 kg rocket fuel block",
                    ),
                };
                return Some(HudPrompt::new(title, detail).progress(cut.progress));
            }
            if let Some(claim) = &o.planet_claim {
                if let Some(prompt) =
                    active_claim_prompt(player, claim, pilot.input.claim_held, false)
                {
                    if let Some(salvage) = self.salvage_observation(player)
                        && salvage.ready_to_cut
                    {
                        return Some(HudPrompt::new(
                            format!("SALVAGE · {}", salvage.target_kind.label()),
                            format!(
                                "Hold RB / J (1.5 s) · cut {:.0} kg foundry alloy",
                                salvage.yield_mass * 1000.0
                            ),
                        ));
                    }
                    return Some(prompt);
                }
            } else if let Some(post) = o
                .outpost
                .as_ref()
                .filter(|p| p.capture_status != CaptureStatus::Secured)
            {
                return Some(
                    HudPrompt::new(
                        format!("Outpost {}", post.id.0),
                        post.capture_status.label(),
                    )
                    .progress(post.capture_progress),
                );
            }
            if let Some(salvage) = self.salvage_observation(player)
                && salvage.cutting
            {
                return Some(
                    HudPrompt::new(
                        format!("Torch-cutting {}", salvage.target_kind.label()),
                        format!(
                            "Keep holding RB / J · yields {:.0} kg foundry alloy",
                            salvage.yield_mass * 1000.0
                        ),
                    )
                    .progress(salvage.progress),
                );
            }
            if let Some(cut) = self.evergreen_cut_observation(player)
                && cut.cutting
            {
                let (title, detail) = match cut.kind {
                    super::evergreen::EvergreenCutKind::PruneBough => (
                        "Pruning evergreen bough",
                        "Keep holding RB / J · drops 150 kg log (tree regrows)",
                    ),
                    super::evergreen::EvergreenCutKind::CrosscutLog => (
                        "Crosscutting timber log",
                        "Keep holding RB / J · yields 75 kg rocket fuel block",
                    ),
                };
                return Some(HudPrompt::new(title, detail).progress(cut.progress));
            }
            if let Some(deploy) = self.forward_outpost_deploy_observation(player) {
                if deploy.deploying {
                    return Some(
                        HudPrompt::new("Deploying Forward Foundry", "Keep holding RB / J")
                            .progress(deploy.progress),
                    );
                }
                if deploy.can_deploy {
                    let detail = if matches!((tank, readiness), (None, TransferResult::Ready)) {
                        format!("Hold RB / J (1.5 s) · {transfer_key} to board")
                    } else {
                        "Hold RB / J for 1.5 s (unpacks kit)".into()
                    };
                    return Some(HudPrompt::new("DEPLOY FORWARD FOUNDRY", detail));
                }
            }
            match (tank, readiness) {
                (
                    Some(_),
                    TransferResult::Ready
                    | TransferResult::MustBeSupported
                    | TransferResult::TankNotSettled,
                ) => {
                    return Some(HudPrompt::new(
                        "At your tank's hatch",
                        format!("{transfer_key} to board"),
                    ));
                }
                (None, TransferResult::Ready) => {
                    if let Some(claim) = o
                        .planet_claim
                        .as_ref()
                        .filter(|c| c.status == PlanetClaimStatus::Ready)
                    {
                        let title = if claim.flag.is_some() {
                            "Lower enemy flag"
                        } else {
                            "Claim this planet"
                        };
                        return Some(HudPrompt::new(
                            title,
                            format!("Hold {} · {transfer_key} to board", claim_button(player)),
                        ));
                    }
                    return Some(HudPrompt::new(
                        "At your hatch",
                        format!("{transfer_key} to board"),
                    ));
                }
                (None, TransferResult::MustBeSupported) => {
                    let detail = if o.pilot_support_planet == Some(pilot.planet) {
                        "Stand still to board"
                    } else {
                        "Stand on the ship's planet"
                    };
                    return Some(HudPrompt::new("At your hatch", detail));
                }
                _ => {}
            }
            if let Some(prompt) = self.forward_outpost_prompt(player, o) {
                return Some(prompt);
            }
            if let Some(salvage) = self.salvage_observation(player) {
                if salvage.ready_to_cut {
                    return Some(HudPrompt::new(
                        format!("SALVAGE · {}", salvage.target_kind.label()),
                        format!(
                            "Hold RB / J (1.5 s) · cut {:.0} kg foundry alloy",
                            salvage.yield_mass * 1000.0
                        ),
                    ));
                }
                if salvage.low_energy {
                    return Some(HudPrompt::warning(
                        "Torch low energy",
                        "Recharge suit energy before cutting salvage",
                    ));
                }
            }
            if let Some(cut) = self.evergreen_cut_observation(player)
                && cut.ready_to_cut
            {
                let (title, detail) = match cut.kind {
                    super::evergreen::EvergreenCutKind::PruneBough => (
                        "EVERGREEN · Prune bough",
                        "Hold RB / J (1.2 s) · drop 150 kg log (standing tree regrows)",
                    ),
                    super::evergreen::EvergreenCutKind::CrosscutLog => (
                        "EVERGREEN · Crosscut log",
                        "Hold RB / J (1.2 s) · split 75 kg fuel block for FuelPress",
                    ),
                };
                return Some(HudPrompt::new(title, detail));
            }
            if matches!(o.hand, Some(SurfaceHand::Reachable { .. })) {
                return Some(HudPrompt::new(
                    "Loose material",
                    format!("{} to grip", hand_button(player)),
                ));
            }
            if let Some(mining) = o.mining.as_ref().filter(|m| m.held) {
                return Some(HudPrompt::new(
                    "Mining",
                    format!("Removed {} cells", mining.removed_cells),
                ));
            }
            if let Some(claim) = &o.planet_claim
                && let Some(prompt) = passive_claim_prompt(player, claim)
            {
                return Some(prompt);
            }
            return None;
        }
        match o.landing.phase {
            LandingPhase::Landed if self.is_grip_trial() => {
                Some(HudPrompt::new("Pilot aboard", "A / Space to lift off"))
            }
            LandingPhase::Landed => {
                if let Some(repair) = self.field_repair_observation(player) {
                    if repair.active {
                        let pct =
                            (repair.health / repair.max_health.max(1.0) * 100.0).round() as u32;
                        let detail = if repair.base_boosted {
                            format!(
                                "Foundry + Base +{:.0}%/s · {transfer_key} to exit",
                                repair.rate_per_second
                            )
                        } else {
                            format!(
                                "Anchored Foundry +{:.0}%/s · {transfer_key} to exit",
                                repair.rate_per_second
                            )
                        };
                        Some(
                            HudPrompt::new(format!("FIELD REPAIR · {pct}%"), detail).progress(
                                (repair.health / repair.max_health.max(1.0)).clamp(0.0, 1.0),
                            ),
                        )
                    } else if let Some((kind, badges)) =
                        self.foundry_capability_summary(repair.planet, player, repair.kit_loaded)
                    {
                        Some(HudPrompt::new(
                            format!("{kind} pad · 2x rebuild"),
                            format!("{badges} · {transfer_key} to exit"),
                        ))
                    } else {
                        Some(HudPrompt::new("Landed", format!("{transfer_key} to exit")))
                    }
                } else {
                    Some(HudPrompt::new("Landed", format!("{transfer_key} to exit")))
                }
            }
            LandingPhase::Settling => Some(HudPrompt::new("Settling", "Hold steady to land")),
            LandingPhase::Assisted => Some(HudPrompt::new(
                "Landing assist",
                "Rear first; ease onto both feet",
            )),
            LandingPhase::Flying => o
                .heavy_launch
                .filter(|pad| !self.combat_enabled() && pad.orbital_target && pad.boarded)
                .map(|pad| heavy_launch_prompt(pad, false)),
        }
    }

    fn hand_prompt(&self, player: usize, o: &SurfaceSortieObservation) -> Option<HudPrompt> {
        if let Some(pad) = o.heavy_launch
            && !(self.combat_enabled() && pad.launch_phase_complete())
            && (pad.airborne
                || pad.burning
                || pad.harnessed
                || pad.hand.is_some()
                || pad.pier_aligned[0]
                || pad.pier_aligned[1]
                || pad.deck_aligned
                || pad.tank_aligned
                || pad.core_aligned
                || pad.turret.is_some_and(|t| !t.anchored && t.bedrock_ready)
                || !matches!(o.hand, Some(SurfaceHand::Holding { .. })))
        {
            return Some(heavy_launch_prompt(pad, self.combat_enabled()));
        }
        if let Some(pad) = o.heavy_launch
            && self.combat_enabled()
            && pad.launch_phase_complete()
            && let Some(f) = pad.foundry
            && f.anchored
            && f.active_recipe == Some(FoundryRecipe::MineralIngot)
            && (f.smelting || (f.ore_ready && !matches!(o.hand, Some(SurfaceHand::Holding { .. }))))
        {
            return Some(if f.smelting {
                HudPrompt::new("Smelting base minerals (+25)", "Keep holding RB / J")
                    .progress(f.progress)
            } else {
                HudPrompt::new(
                    "Foundry ready (+25 minerals)",
                    "Stand beside foundry hearth · hold RB / J for 1.5 s (75 kg ORE)",
                )
            });
        }
        if let Some(pad) = o.launch
            && (pad.airborne
                || pad.burning
                || pad.hand.is_some()
                || !matches!(o.hand, Some(SurfaceHand::Holding { .. })))
        {
            return Some(launch_prompt(pad));
        }
        if let Some(shop) = o.workshop
            && (shop.carrying_motor
                || shop.hand.is_some()
                || !matches!(o.hand, Some(SurfaceHand::Holding { .. })))
        {
            return Some(workshop_prompt(shop));
        }
        if let Some(work) = o.field_build
            && work.hand.is_some()
        {
            let title = if work.withdrawing {
                "Pulling peg"
            } else {
                "Driving pin"
            };
            return Some(HudPrompt::new(title, "Keep holding RB / J").progress(work.progress));
        }
        if matches!(o.hand, None | Some(SurfaceHand::Missed))
            && let Some(bed) = &self.grass
        {
            let pilot = &self.pilots[player];
            if pilot.seed_in_reach(&self.world, bed) {
                if o.carried_seed.is_none() {
                    return Some(HudPrompt::new(
                        "Grass seed",
                        format!("{} to collect", hand_button(player)),
                    ));
                }
                if matches!(o.hand, Some(SurfaceHand::Missed)) {
                    return Some(HudPrompt::new(
                        "Seed pocket full",
                        "You already have a seed",
                    ));
                }
            } else if o.carried_seed.is_some() {
                if bed.can_sow(&self.world, pilot) {
                    return Some(HudPrompt::new(
                        "Plant grass",
                        format!("{} to plant", hand_button(player)),
                    ));
                }
                if matches!(o.hand, Some(SurfaceHand::Missed)) {
                    return Some(HudPrompt::new("Seed kept", "Stand on clear, exposed soil"));
                }
            } else if o.location == PilotLocation::OnFoot
                && pilot
                    .last_sowing_tick
                    .is_some_and(|tick| o.tick.saturating_sub(tick) < 120)
            {
                return Some(HudPrompt::new("Seed planted", "Step aside to let it grow"));
            }
        }
        match o.hand {
            Some(SurfaceHand::Lost(cause)) => {
                return Some(HudPrompt::warning(cause.label(), "Get close and try again"));
            }
            Some(SurfaceHand::Missed) => {
                return Some(HudPrompt::new(
                    "Nothing in reach",
                    "Face a loose piece of material",
                ));
            }
            Some(SurfaceHand::Holding { motion, force, .. }) => {
                let warning = matches!(motion, GripMotion::NeedFooting | GripMotion::Stalled);
                if warning || !self.is_grip_trial() {
                    let detail = format!("{force:.2} kN · {} to release", hand_button(player));
                    return Some(if warning {
                        HudPrompt::warning(motion.label(), detail)
                    } else {
                        HudPrompt::new(motion.label(), detail)
                    });
                }
            }
            _ => {}
        }
        if let Some(work) = o.field_build {
            if work.broken {
                return Some(HudPrompt::warning(
                    "Broken pin",
                    "Stay clear of falling timber · R restarts",
                ));
            }
            return Some(match work.pins {
                [Some(_), Some(_), Some(_)] if work.load_dropped => {
                    HudPrompt::new("Shelter pinned", "Three live pins · E / RT mines")
                }
                [Some(_), Some(_), Some(_)] => {
                    HudPrompt::new("Shelter pinned", "X / K drops a load on the roof")
                }
                [Some(_), Some(_), None] => {
                    HudPrompt::new("Wall up", "Lay the beam on top · hold RB / J")
                }
                [Some(_), None, None] => HudPrompt::new(
                    "Base pinned",
                    "Stack the other block · RB / J fits or unpins",
                ),
                [None, None, None] => {
                    HudPrompt::new("Peg the base", "Hold RB / J to pin · Down / S grips")
                }
                _ => HudPrompt::warning("Support lost", "Stay clear of falling timber"),
            });
        }
        if !self.is_grip_trial() || o.location != PilotLocation::OnFoot {
            return None;
        }
        // The opposite entrance can be clear throughout the exercise.
        // The near one may open while the pilot is still out of range.
        let held = matches!(o.hand, Some(SurfaceHand::Holding { .. }));
        let readiness = self.ship_readiness(player);
        match readiness {
            TransferResult::TooFar if self.boarding_access(player)[0].is_none() => {
                let detail = match o.hand {
                    Some(SurfaceHand::Holding { .. }) => "Pull right to clear the hatch",
                    Some(SurfaceHand::Reachable { .. }) => "Pad Down / S to grip the beam",
                    _ => "Step closer and face the beam",
                };
                Some(HudPrompt::new("Hatch blocked", detail))
            }
            TransferResult::Ready => {
                // Boarding releases the hand. Let the pilot hold the way
                // open if the beam would slide back as soon as they let go.
                let detail = if held {
                    "B/X boards · Pad Down/S lets go"
                } else {
                    "B / X to board the ship"
                };
                Some(HudPrompt::new("Ready to board", detail))
            }
            TransferResult::MustBeSupported | TransferResult::TooFar if held => {
                Some(HudPrompt::new("Hatch clear", "Pad Down / S to let go"))
            }
            TransferResult::MustBeSupported => {
                Some(HudPrompt::new("Hatch clear", "Stand still on the ground"))
            }
            TransferResult::TooFar => {
                Some(HudPrompt::new("Hatch clear", "Walk toward the cyan marker"))
            }
            _ => None,
        }
    }
}

fn workshop_prompt(shop: WorkshopObservation) -> HudPrompt {
    if shop.broken {
        return HudPrompt::warning("Stand broken", "Stay clear · R restarts");
    }
    if shop.hand.is_some() {
        let title = if shop.sawing {
            "Sawing board"
        } else if shop.withdrawing {
            "Pulling peg"
        } else {
            "Driving pin"
        };
        return HudPrompt::new(title, "Keep holding RB / J").progress(shop.progress);
    }
    if shop.burning {
        return HudPrompt::new(
            "Proof burn",
            format!("{:.2} s left · release X / K to stop", shop.remaining),
        )
        .progress(shop.remaining / engine_rapier::thruster::BURN_SECONDS);
    }
    let used = shop.remaining < engine_rapier::thruster::BURN_SECONDS;
    if shop.carrying_motor {
        return if used {
            HudPrompt::new("Latch open", "Tug back · Down / S lets the motor tip")
        } else {
            HudPrompt::new(
                "Carry the motor",
                "Press it upright to the block · RB / J clamps",
            )
        };
    }
    match (shop.foot.is_some(), shop.clamp.is_some(), shop.low) {
        (false, false, _) => HudPrompt::new("Peg the block", "Face it and hold RB / J for 1 s"),
        (true, false, _) if used => {
            HudPrompt::new("Fit the mill", "Push the flat motor to the block · RB / J")
        }
        (true, false, _) => HudPrompt::new(
            "Fetch the motor",
            "Hop past it · face the bell · Down / S grips",
        ),
        (false, true, false) => HudPrompt::warning("Footing lost", "Valve closed · stay clear"),
        (true, true, false) if used => HudPrompt::new(
            format!("{:.2} s left", shop.remaining),
            "Face the motor · RB / J opens the latch",
        ),
        (true, true, false) if shop.ready => {
            HudPrompt::new("Stand ready", "Hold pad X / K for a proof burn")
        }
        (true, true, false) => {
            HudPrompt::new("Motor clamped", "Stand 2 m back · keep exhaust clear")
        }
        (true, true, true) => HudPrompt::new(
            "End clamp fitted",
            "Go to the bare end · RB / J pulls the peg",
        ),
        (false, true, true) if shop.cuts == 3 => HudPrompt::new(
            "Three boards cut",
            "Down / S grips · RB / J pins a flat board",
        ),
        (false, true, true) => HudPrompt::new(
            format!("{} / 3 boards", shop.cuts),
            "Saw from the nozzle end · hold RB / J",
        ),
    }
}

fn launch_prompt(pad: LaunchObservation) -> HudPrompt {
    if pad.broken {
        return HudPrompt::warning("Pad failed", "Stay clear · R restarts");
    }
    if pad.airborne {
        if let Some(tank) = pad.tank {
            let fuel_frac = if tank.capacity > 0. {
                (tank.fuel / tank.capacity).clamp(0., 1.)
            } else {
                0.
            };
            if pad.escaped {
                let prompt = HudPrompt::new(
                    format!("ESCAPED PLANET  {:.0} m", pad.height.max(0.)),
                    format!(
                        "{:.1} m/s > {:.1} m/s esc · {:.1} kg fuel",
                        pad.speed,
                        pad.escape_speed,
                        tank.fuel * 1000.
                    ),
                );
                return if pad.burning {
                    prompt.progress(fuel_frac)
                } else {
                    prompt
                };
            }
            if pad.burning {
                return HudPrompt::new(
                    format!("Burn  {:.1} m · {:.1} m/s", pad.height.max(0.), pad.speed),
                    format!(
                        "{:.1}/{:.1} kg fuel · esc {:.1} m/s",
                        tank.fuel * 1000.,
                        tank.capacity * 1000.,
                        pad.escape_speed
                    ),
                )
                .progress(fuel_frac);
            }
            return HudPrompt::new(
                format!("Suborbital  apogee {:.1} m", pad.apogee),
                format!(
                    "Now {:.1} m · {:.1}/{:.1} m/s esc · R restarts",
                    pad.height.max(0.),
                    pad.speed,
                    pad.escape_speed
                ),
            );
        }
        if pad.burning {
            return HudPrompt::new(
                format!("Launch  {:.1} m", pad.height.max(0.)),
                format!("{:.2} s left · release X / K to cut", pad.remaining),
            )
            .progress(pad.remaining / engine_rapier::thruster::BURN_SECONDS);
        }
        return HudPrompt::new(
            format!("Apogee  {:.1} m", pad.apogee),
            format!("Now {:.1} m · R restarts", pad.height.max(0.)),
        );
    }
    if pad.hand.is_some() {
        let title = if pad.pressing_fuel {
            "Pressing propellant"
        } else if pad.withdrawing {
            "Pulling proof pin"
        } else if pad.mounted {
            "Pinning proof"
        } else if pad.guides.iter().all(Option::is_some) {
            "Clamping nose"
        } else {
            "Driving guide pin"
        };
        return HudPrompt::new(title, "Keep holding RB / J").progress(pad.progress);
    }
    if pad.burning {
        let total = pad.tank.map_or(engine_rapier::thruster::BURN_SECONDS, |_| {
            engine_rapier::thruster::tank::CAPACITY / engine_rapier::thruster::tank::BURN_RATE
        });
        return HudPrompt::new(
            "Proof burn",
            format!("{:.2} s left · release X / K to stop", pad.remaining),
        )
        .progress((pad.remaining / total).clamp(0., 1.));
    }
    if pad.sills.iter().any(Option::is_none) {
        return HudPrompt::warning("Sill footing lost", "Valve closed · R restarts");
    }
    if !pad.exhaust_clear {
        return HudPrompt::warning("Exhaust blocked", "Clear the pit beneath the nozzle");
    }
    if pad.proof_ready {
        return HudPrompt::new("Proof ready", "Hold pad X / K for a proof burn");
    }
    if pad.ready {
        if let Some(tank) = pad.tank {
            return HudPrompt::new(
                "Pad ready",
                format!(
                    "Hold pad X / K ({:.1} kg fuel, {:.1} s)",
                    tank.fuel * 1000.,
                    pad.remaining
                ),
            );
        }
        return HudPrompt::new(
            "Pad ready",
            format!("Hold pad X / K to launch ({:.2} s)", pad.remaining),
        );
    }
    if let Some(tank) = pad.tank {
        if pad.mounted && tank.fuel <= 0. && pad.remaining <= 0. {
            return HudPrompt::warning(
                "Tank dry · motor spent",
                "Bring a board beside the tank · hold RB / J to press fuel",
            );
        }
        if pad.guides[0].is_some()
            && pad.guides[1].is_some()
            && !pad.mounted
            && tank.fuel < tank.capacity - 1e-4
        {
            return HudPrompt::new(
                format!(
                    "Fuel  {:.1}/{:.1} kg",
                    tank.fuel * 1000.,
                    tank.capacity * 1000.
                ),
                "Carry boards to tank + RB / J to press · Down / S slides tank to stop",
            );
        }
    }
    match (
        pad.guides[1].is_some(),
        pad.guides[0].is_some(),
        pad.mounted,
    ) {
        (false, _, _) => HudPrompt::new("Peg the stop", "Face it and hold RB / J for 1 s"),
        (true, false, _) => HudPrompt::new("Peg the table", "Hop the vent · hold RB / J for 1 s"),
        (true, true, false) => HudPrompt::new(
            if pad.tank.is_some() {
                "Fit the fueled tank"
            } else {
                "Fit the nose board"
            },
            "Down / S slides to stop · RB / J clamps",
        ),
        (true, true, true) if pad.restrained => {
            HudPrompt::new("Proof pinned", "Back 2 m to proof, or RB / J to pull pin")
        }
        (true, true, true) => {
            HudPrompt::new("Nose clamped", "Back 2 m onto bank · hold X / K to launch")
        }
    }
}

fn heavy_launch_stage_tag(pad: HeavyLaunchObservation) -> &'static str {
    if pad.foundry.is_none() {
        return "";
    }
    if pad.scratch_ship {
        if pad.scratch_deploy_ready {
            "[6/6] "
        } else if pad.airborne || pad.ready {
            "[5/6] "
        } else if pad.foundry.is_some_and(|f| !f.anchored) || pad.sills.iter().any(Option::is_none)
        {
            "[1/6] "
        } else if !pad.deck_bolted || !pad.tank_cast {
            "[2/6] "
        } else if !pad.trench_clear || pad.trench_depth < 2.15 {
            "[3/6] "
        } else {
            "[4/6] "
        }
    } else if pad.airborne {
        if pad.harnessed { "[5/6] " } else { "[6/6] " }
    } else if pad.foundry.is_some_and(|f| !f.anchored) || pad.sills.iter().any(Option::is_none) {
        "[1/6] "
    } else if !pad.deck_bolted || !pad.tank_cast {
        "[2/6] "
    } else if !pad.trench_clear || pad.trench_depth < 2.15 {
        "[3/6] "
    } else if !pad.harnessed || !pad.ready {
        "[4/6] "
    } else {
        "[5/6] "
    }
}

fn heavy_launch_prompt(pad: HeavyLaunchObservation, combat: bool) -> HudPrompt {
    let tag = heavy_launch_stage_tag(pad);
    if pad.orbital_target && pad.boarded {
        return HudPrompt::new(
            "STARSHIP BOARDED",
            "Space / A thrusts · A/D turns · S brakes · R restarts",
        );
    }
    if pad.broken && !combat {
        return HudPrompt::warning("Pad failed", "Stay clear · R restarts");
    }
    if pad.airborne {
        let fuel_frac = if pad.tank.capacity > 0. {
            (pad.tank.fuel / pad.tank.capacity).clamp(0., 1.)
        } else {
            0.
        };
        if pad.scratch_ship {
            if pad.scratch_deploy_ready {
                return HudPrompt::new(
                    format!("{tag}SPACE CLEAR · Press X / B"),
                    "Separate spent booster & deploy your scratch-built Starship",
                )
                .progress(1.0);
            }
            let climb_frac = (pad.height / pad.deploy_altitude.max(1.0)).clamp(0., 1.);
            if pad.burning {
                return HudPrompt::new(
                    format!(
                        "{tag}Ascent · {:.0}/{:.0} m",
                        pad.height.max(0.),
                        pad.deploy_altitude
                    ),
                    format!(
                        "{:.0}/{:.0} kg fuel · D pitches CW · clear atmo to deploy",
                        pad.tank.fuel * 1000.,
                        pad.tank.capacity * 1000.
                    ),
                )
                .progress(climb_frac);
            }
            return HudPrompt::new(
                format!(
                    "{tag}Coast · {:.0}/{:.0} m",
                    pad.height.max(0.),
                    pad.deploy_altitude
                ),
                "Coasting above atmosphere · X / B deploys once space clears",
            )
            .progress(climb_frac);
        }
        if pad.orbital_target {
            if pad.orbital_ready {
                return HudPrompt::new(
                    format!("{tag}AIRLOCK READY · {:.0} m", pad.target_distance),
                    format!(
                        "Press X / B to board starship · Rel {:.1} m/s",
                        pad.target_rel_speed
                    ),
                );
            }
            if !pad.harnessed {
                return HudPrompt::new(
                    format!("{tag}ORBITAL EVA · {:.0} m", pad.target_distance),
                    format!(
                        "Rel {:.1} m/s · A/D + Space RCS · X / B boards (<5 m)",
                        pad.target_rel_speed
                    ),
                );
            }
            if pad.burning {
                return HudPrompt::new(
                    format!("{tag}Orbital burn · {:.0} m", pad.height.max(0.)),
                    format!(
                        "Ship {:.0} m · {:.0}/{:.0} kg fuel · D pitches CW · Release K",
                        pad.target_distance,
                        pad.tank.fuel * 1000.,
                        pad.tank.capacity * 1000.
                    ),
                )
                .progress(fuel_frac);
            }
            return HudPrompt::new(
                format!("{tag}Orbital coast · {:.0} m", pad.height.max(0.)),
                format!(
                    "Ship {:.0} m · Rel {:.1} m/s · Tap S / Down near apogee for EVA",
                    pad.target_distance, pad.target_rel_speed
                ),
            );
        }
        if pad.escaped {
            let title = if pad.harnessed {
                format!("CREWED ESCAPE  {:.0} m", pad.height.max(0.))
            } else {
                format!("ESCAPED (BAILED)  {:.0} m", pad.height.max(0.))
            };
            let prompt = HudPrompt::new(
                title,
                format!(
                    "{:.1} m/s > {:.1} m/s esc · {:.0} kg fuel",
                    pad.speed,
                    pad.escape_speed,
                    pad.tank.fuel * 1000.
                ),
            );
            return if pad.burning {
                prompt.progress(fuel_frac)
            } else {
                prompt
            };
        }
        if pad.burning {
            return HudPrompt::new(
                format!(
                    "Crewed burn  {:.1} m · {:.1} m/s",
                    pad.height.max(0.),
                    pad.speed
                ),
                format!(
                    "{:.0}/{:.0} kg fuel · A/D steers · S unlatches",
                    pad.tank.fuel * 1000.,
                    pad.tank.capacity * 1000.
                ),
            )
            .progress(fuel_frac);
        }
        let status = if pad.harnessed {
            "S / Down unlatches · R restarts"
        } else {
            "Harness detached · Space jetpack · R restarts"
        };
        return HudPrompt::new(
            format!("Suborbital  apogee {:.1} m", pad.apogee),
            format!(
                "Now {:.1} m · {:.1}/{:.1} m/s esc · {status}",
                pad.height.max(0.),
                pad.speed,
                pad.escape_speed
            ),
        );
    }
    if pad.hand.is_some() {
        let title = if pad.foundry.is_some_and(|f| f.anchoring) {
            "Anchoring field foundry".to_string()
        } else if pad.turret.is_some_and(|t| t.anchoring) {
            "Anchoring defense turret".to_string()
        } else if let Some(recipe) = pad
            .foundry
            .filter(|f| f.smelting)
            .and_then(|f| f.active_recipe)
        {
            format!("Smelting {}", recipe.short_label())
        } else if pad.anchoring_sill {
            "Anchoring rail sill".to_string()
        } else if pad.bolting_gantry {
            "Bolting gantry".to_string()
        } else if pad.locking_sled {
            "Locking crawler sled".to_string()
        } else if pad.pressing_fuel {
            if pad.isru_mode {
                "Pressing 75 kg ore fuel".to_string()
            } else {
                "Pressing 75 kg propellant".to_string()
            }
        } else if pad.clamping_core {
            "Bolting starship core".to_string()
        } else if pad.harnessing {
            "Latching pilot harness".to_string()
        } else {
            "Clamping heavy tank".to_string()
        };
        return HudPrompt::new(title, "Keep holding RB / J").progress(pad.progress);
    }
    if pad.field_prep && (!pad.broken || combat) {
        if let Some(f) = pad.foundry {
            if !f.anchored {
                return HudPrompt::new(
                    format!(
                        "{tag}{}",
                        if pad.broken {
                            "Re-anchor foundry"
                        } else {
                            "Anchor field foundry"
                        }
                    ),
                    "Stand on foundry hearth over solid rock · hold RB / J for 1 s",
                );
            }
        }
        if pad.sills[0].is_none() {
            return HudPrompt::new(
                format!(
                    "{tag}{}",
                    if pad.broken {
                        "Re-anchor left sill"
                    } else {
                        "Anchor left rail sill"
                    }
                ),
                "Stand on left tail of left sill over solid rock · hold RB / J for 1 s",
            );
        }
        if pad.sills[1].is_none() {
            return HudPrompt::new(
                format!(
                    "{tag}{}",
                    if pad.broken {
                        "Re-anchor right sill"
                    } else {
                        "Anchor right rail sill"
                    }
                ),
                "Hop to right sill behind crawler sled · hold RB / J for 1 s",
            );
        }
        // Immediate live bolting confirmations take priority over ore-mining
        // suggestions so a pilot who just positioned a pier, truss deck, tank,
        // core, or defense turret sees the green alignment cue right away.
        if combat && pad.turret.is_some_and(|t| !t.anchored && t.bedrock_ready) {
            return HudPrompt::new(
                format!("{tag}BEDROCK READY · Hold RB / J"),
                "Turret steady on solid rock · hold RB / J for 1 s to arm",
            );
        }
        if pad.scratch_pad {
            if pad.piers[0].is_none() && pad.pier_aligned[0] {
                return HudPrompt::new(
                    format!("{tag}FRONT PIER ALIGNED · Hold RB / J"),
                    "Seated on left sill · release grip & hold RB / J for 1 s",
                );
            }
            if pad.piers[1].is_none() && pad.pier_aligned[1] {
                return HudPrompt::new(
                    format!("{tag}REAR PIER ALIGNED · Hold RB / J"),
                    "Seated on left sill · release grip & hold RB / J for 1 s",
                );
            }
            if !pad.deck_bolted && pad.deck_aligned {
                return HudPrompt::new(
                    format!("{tag}TRUSS DECK ALIGNED · Hold RB / J"),
                    "Level across both piers · release grip & hold RB / J for 1 s",
                );
            }
        }
        if pad.sled_locked && !pad.mounted && pad.tank_aligned {
            return HudPrompt::new(
                format!("{tag}TANK ALIGNED · Hold RB / J"),
                "Seated squarely on booster nose · hold RB / J to clamp",
            );
        }
        if pad.scratch_ship && pad.mounted && !pad.core_mounted && pad.core_aligned {
            return HudPrompt::new(
                format!("{tag}CORE ALIGNED · Hold RB / J"),
                "Centered atop fueled tank · hold RB / J to bolt stage clamp",
            );
        }
        if combat && pad.turret.is_some_and(|t| !t.anchored) {
            return HudPrompt::new(
                format!("{tag}Deploy defense turret"),
                "Carry 72 kg turret onto bedrock left of foundry · hold RB / J for 1 s",
            );
        }
        if let Some(f) = pad.foundry
            && let Some(recipe) = f.active_recipe
            && f.ore_ready
        {
            if !f.bed_clear {
                return HudPrompt::new(
                    format!("{tag}Clear hearth"),
                    format!(
                        "Step onto left rail sill to cast {} · hold RB / J for 1.5 s",
                        recipe.label()
                    ),
                );
            }
            let suffix = if combat {
                " · Y / T cycles recipe"
            } else {
                ""
            };
            return HudPrompt::new(
                format!("{tag}Smelt {}", recipe.short_label()),
                format!(
                    "Stand beside hearth for {} · hold RB / J for 1.5 s (75 kg ORE){suffix}",
                    recipe.label()
                ),
            );
        }
        if let Some(f) = pad.foundry
            && let Some(recipe) = f.active_recipe
            && (match recipe {
                FoundryRecipe::FrontPier => pad.piers[0].is_none(),
                FoundryRecipe::RearPier => pad.piers[0].is_some() && pad.piers[1].is_none(),
                FoundryRecipe::TrussDeck => {
                    pad.piers[0].is_some() && pad.piers[1].is_some() && !pad.deck_bolted
                }
                FoundryRecipe::HeavyTank => pad.deck_bolted && !pad.tank_cast,
                FoundryRecipe::StarshipCore => {
                    pad.scratch_ship
                        && pad.mounted
                        && pad.tank.fuel >= pad.tank.capacity - 1e-4
                        && !pad.core_cast
                }
                FoundryRecipe::FoundryCanopy => combat && pad.canopy.is_none(),
                FoundryRecipe::DefenseTurret => combat && pad.turret.is_none(),
                FoundryRecipe::MineralIngot => false,
            })
        {
            let defense_hint =
                if combat && pad.rival_in_orbit && pad.canopy.is_none() && pad.turret.is_none() {
                    " · Y/T for Canopy/Turret"
                } else {
                    ""
                };
            let have_loose_ore = pad.feedstock_count > pad.ore_on_gantry;
            if have_loose_ore {
                return HudPrompt::new(
                    format!("{tag}Feed ORE: {}", recipe.short_label()),
                    format!(
                        "Grip 75 kg ore (Down / S) · stage on hearth for {}{defense_hint}",
                        recipe.label()
                    ),
                );
            }
            return HudPrompt::new(
                format!("{tag}Mine ORE: {}", recipe.short_label()),
                format!(
                    "Mine golden ORE vein left of foundry with RT / E (2 cells = 75 kg · {} cast){defense_hint}",
                    f.casts_completed
                ),
            );
        }
        if pad.scratch_pad {
            if pad.piers[0].is_none() {
                if pad.pier_aligned[0] {
                    return HudPrompt::new(
                        format!("{tag}FRONT PIER ALIGNED · Hold RB / J"),
                        "Seated on left sill · hold RB / J for 1 s to bolt",
                    );
                }
                return HudPrompt::new(
                    format!("{tag}Erect front pier"),
                    "Carry 72 kg crib pier onto left sill stop mark · hold RB / J for 1 s",
                );
            }
            if pad.piers[1].is_none() {
                if pad.pier_aligned[1] {
                    return HudPrompt::new(
                        format!("{tag}REAR PIER ALIGNED · Hold RB / J"),
                        "Seated on left sill · hold RB / J for 1 s to bolt",
                    );
                }
                return HudPrompt::new(
                    format!("{tag}Erect rear pier"),
                    "Carry 72 kg rear pier onto left sill mark · hold RB / J for 1 s",
                );
            }
            if !pad.deck_bolted {
                if pad.deck_aligned {
                    return HudPrompt::new(
                        format!("{tag}TRUSS DECK ALIGNED · Hold RB / J"),
                        "Level across both piers · hold RB / J for 1 s to bolt",
                    );
                }
                return HudPrompt::new(
                    format!("{tag}Hoist truss deck"),
                    "Place 3.1 m alloy truss across both piers · hold RB / J for 1 s",
                );
            }
        }
        if !pad.trench_clear || pad.trench_depth < 2.15 {
            return HudPrompt::new(
                format!("{tag}Dig trench {:.1}/2.2 m", pad.trench_depth),
                "Stand on right rim · aim down · hold RT / E (Y / T cycles width)",
            )
            .progress((pad.trench_depth / 2.2).clamp(0., 1.));
        }
        if pad.isru_mode && !pad.airborne && !pad.harnessed {
            if !pad.tank_on_gantry {
                return HudPrompt::new(
                    format!("{tag}Airlift heavy tank"),
                    "Grip 45 kg tank on rock (Down / S) · jetpack-lift onto gantry deck",
                );
            }
            let needed = ((pad.tank.capacity - pad.tank.fuel) / 0.075).round() as usize;
            if pad.ore_on_gantry < needed {
                let loose_ground_ore = pad.feedstock_count > pad.ore_on_gantry;
                if loose_ground_ore {
                    return HudPrompt::new(
                        format!("{tag}Airlift ore {}/{}", pad.ore_on_gantry, needed),
                        "Grip 75 kg ore (Down / S) · jetpack-lift onto gantry left of tank",
                    );
                }
                return HudPrompt::new(
                    format!("{tag}Mine fuel ore {}/{}", pad.ore_on_gantry, needed),
                    "Mine golden ORE beside left sill with RT / E (2 cells = 75 kg boulder)",
                );
            }
        }
    }
    if pad.sills.iter().any(Option::is_none) {
        return HudPrompt::warning("Sill footing lost", "Valve closed · R restarts");
    }
    if pad.harnessed {
        if pad.ready {
            if pad.scratch_ship {
                return HudPrompt::new(
                    format!("{tag}READY FOR LIFTOFF"),
                    format!(
                        "Hold X / K to ignite ({:.0} kg) · climb past {:.0} m to deploy",
                        pad.tank.fuel * 1000.,
                        pad.deploy_altitude
                    ),
                )
                .progress(1.0);
            }
            if pad.orbital_target {
                if pad.launch_window_open {
                    return HudPrompt::new(
                        format!("{tag}WINDOW OPEN · {:.0} m", pad.target_distance),
                        format!(
                            "Hold X / K to ignite ({:.0} kg) · D pitches CW · S unlatches",
                            pad.tank.fuel * 1000.
                        ),
                    )
                    .progress(1.0);
                }
                return HudPrompt::new(
                    format!(
                        "{tag}Window in {:.0} s · {:.0} m",
                        pad.launch_window_eta.ceil(),
                        pad.target_distance
                    ),
                    format!(
                        "Wait for overhead pass · Hold X / K ({:.0} kg) · D pitches CW",
                        pad.tank.fuel * 1000.
                    ),
                );
            }
            return HudPrompt::new(
                "Crew strapped in · ready",
                format!(
                    "Hold X / K to launch ({:.0} kg, {:.1} s) · A/D steers · S unlatches",
                    pad.tank.fuel * 1000.,
                    pad.remaining
                ),
            );
        }
        if !pad.exhaust_clear {
            return HudPrompt::warning(
                "Exhaust blocked",
                "S / Down unlatches · clear the pit beneath the nozzle",
            );
        }
        return HudPrompt::warning(
            "Tank dry",
            "S / Down unlatches · press 75 kg workshop blocks into tank",
        );
    }
    if !pad.sled_locked {
        if pad.exhaust_clear {
            return HudPrompt::new(
                format!("{tag}Lock crawler sled"),
                "Stand beside right runner · hold RB / J for 1 s to lock",
            );
        }
        return HudPrompt::new(
            format!("{tag}Roll crawler sled"),
            "135 kg booster won't lift · Down / S grips sled handle · push left to gantry",
        );
    }
    if !pad.mounted {
        if pad.tank_aligned {
            return HudPrompt::new(
                format!("{tag}TANK ALIGNED · Hold RB / J"),
                "Seated squarely on booster nose · hold RB / J to clamp",
            );
        }
        return HudPrompt::new(
            format!("{tag}Mount heavy tank"),
            "Hop onto gantry · Down / S slides 45 kg tank onto booster · RB / J clamps",
        );
    }
    if pad.tank.fuel < pad.tank.capacity - 1e-4 && pad.feedstock_count > 0 {
        return HudPrompt::new(
            format!(
                "{tag}Fuel {:.0}/{:.0} kg",
                pad.tank.fuel * 1000.,
                pad.tank.capacity * 1000.
            ),
            "Pull 75 kg blocks toward tank · stand between · face tank + RB / J",
        );
    }
    if pad.scratch_ship && !pad.core_mounted {
        if pad.core_aligned {
            return HudPrompt::new(
                format!("{tag}CORE ALIGNED · Hold RB / J"),
                "Centered atop fueled tank · hold RB / J to bolt stage clamp",
            );
        }
        return HudPrompt::new(
            format!("{tag}Mount starship core"),
            "Airlift 45 kg core atop fueled tank · stand beside + hold RB / J",
        );
    }
    if pad.scratch_ship {
        return HudPrompt::new(
            format!("{tag}Board starship core"),
            "Hop atop bolted starship core, center boots, and hold RB / J",
        );
    }
    HudPrompt::new(
        format!("{tag}Board crew deck"),
        "Hop atop the heavy tank, center boots, and hold RB / J to latch harness",
    )
}

fn hand_button(player: usize) -> &'static str {
    if player == 0 {
        "Pad Down / S"
    } else {
        "Pad Down / Num 5"
    }
}

fn recovery_prompt(r: &SurfaceRecoveryObservation) -> Option<HudPrompt> {
    use SurfaceRecoveryStatus::*;
    Some(match r.status {
        ClearanceBlocked => HudPrompt::warning("Rebuild blocked", "Move to clear ground")
            .progress(r.rebuild_progress),
        HatchBlocked => HudPrompt::warning("Rebuild blocked", "Clear space for the hatch")
            .progress(r.rebuild_progress),
        Rebuilding => HudPrompt::new(
            if r.foundry_assisted {
                "Foundry-assisted rebuild (2x)"
            } else {
                "Rebuilding ship"
            },
            "Stand still",
        )
        .progress(r.rebuild_progress),
        NeedBalance => HudPrompt::new("Recover your balance", "Then stand still to rebuild"),
        NeedSettle => HudPrompt::new("Ready to rebuild", "Stand still"),
        NeedSupport => HudPrompt::new("Ship lost", "Reach solid ground to rebuild"),
        // Claim/landing prompts give the actionable next step in these states.
        ShipAvailable | Scuttling | LandPod | NeedOwnedPlanet => return None,
    })
}

fn loss_label(id: TankId, reason: TankLossReason) -> String {
    let event = match reason {
        TankLossReason::BaseDestroyed => "lost with base",
        TankLossReason::TankDestroyed => "destroyed",
        TankLossReason::Retired => "retired",
    };
    format!("T{} {event}", id.number())
}

impl SurfaceSortieState {
    fn production_detail(&self, production: TankProduction, home: usize) -> Option<String> {
        use TankProduction::*;
        // Keep a loss legible for two seconds, including when another
        // chassis is bought immediately. Never extend the actual event.
        if let Some(loss) = self.last_production_loss(home)
            && (1..120).contains(&self.tick().saturating_sub(loss.tick))
        {
            return Some(loss_label(loss.job.id, loss.reason));
        }
        let (job, owner) = match production {
            Waiting {
                reason: TankWait::Base,
                ..
            }
            | Lost { .. } => return None,
            Waiting { recipe, .. } => {
                let cost = recipe.cost;
                return Some(format!(
                    "Cost {}M {}E · {}s",
                    cost.minerals,
                    cost.energy,
                    recipe.duration.as_secs_f32()
                ));
            }
            Building { job, owner, .. } | Ready { job, owner } | Assigned { job, owner } => {
                (job, Some(owner))
            }
            Paused { job, owner, .. } => (job, owner),
        };
        let health = self.world.physics.tanks.health(job.id)?;
        let armor = (100. * health / crate::tanks::TANK_HEALTH).ceil();
        let side = owner.map_or_else(|| "Neutral".to_owned(), |p| format!("P{}", p.index() + 1));
        Some(format!("{side} · armor {armor:.0}%"))
    }

    fn production_label(&self, production: TankProduction, project: BaseProject) -> Option<String> {
        use crate::{bases::stores::Shortage, tanks::AssemblyStatus};
        use TankProduction::*;
        let percent = |job: TankJob, elapsed: Duration| {
            (100. * elapsed.as_secs_f64() / job.recipe.duration.as_secs_f64()).floor() as u32
        };
        Some(match production {
            Waiting { recipe, reason } => {
                let cost = recipe.cost;
                match reason {
                    TankWait::Base => return None,
                    TankWait::Healing => "Tank · healing first".into(),
                    TankWait::Site => "Tank · checking site".into(),
                    TankWait::Occupied => "Tank · site blocked".into(),
                    TankWait::Unsupported => "Tank · no footing".into(),
                    TankWait::OutOfReach => "Tank · site too far".into(),
                    TankWait::SearchLimit => "Tank · search limit".into(),
                    TankWait::Quota => "Tank slot full".into(),
                    TankWait::Capacity => "Tank · world full".into(),
                    TankWait::Resources(shortage) => {
                        let stores = project.stores?;
                        let energy = (f64::from(cost.energy) - stores.energy.amount).ceil() as u32;
                        let minerals =
                            (f64::from(cost.minerals) - stores.minerals.amount).ceil() as u32;
                        match shortage {
                            Shortage::Energy => format!("Tank · {energy} energy short"),
                            Shortage::Minerals => format!(
                                "Tank · {minerals} mineral{} short",
                                if minerals == 1 { "" } else { "s" }
                            ),
                            Shortage::Both => format!("Tank · short {minerals}M {energy}E"),
                        }
                    }
                }
            }
            Building {
                job,
                owner,
                elapsed,
            } if owner != job.payer => format!(
                "T{} {}% · now P{}",
                job.id.number(),
                percent(job, elapsed),
                owner.index() + 1
            ),
            Building { job, elapsed, .. } => {
                let cost = job.recipe.cost;
                format!(
                    "T{} {}% · paid {}M {}E",
                    job.id.number(),
                    percent(job, elapsed),
                    cost.minerals,
                    cost.energy
                )
            }
            Paused {
                job,
                owner,
                elapsed,
                reason,
            } => {
                let reason = match reason {
                    AssemblyStatus::Neutral => "neutral",
                    AssemblyStatus::BaseUnavailable => "base paused",
                    AssemblyStatus::OutOfReach => "too far",
                    AssemblyStatus::Unsupported => "no support",
                    AssemblyStatus::Tilted => "tilted",
                    AssemblyStatus::Moving => "moving",
                    AssemblyStatus::Settling => "settling",
                    AssemblyStatus::Working => unreachable!("working builds have their own label"),
                };
                let prefix = match owner {
                    Some(owner) if owner != job.payer => format!("P{} ", owner.index() + 1),
                    _ => String::new(),
                };
                format!(
                    "{prefix}T{} {}% · {reason}",
                    job.id.number(),
                    percent(job, elapsed)
                )
            }
            Ready { job, .. } => format!("T{} 100% · at capacity", job.id.number()),
            Assigned { job, .. } => {
                let duty = match self.world.physics.tanks.lease(job.id)? {
                    TankLease::Ai => "guarding",
                    TankLease::Boarding(_) => "boarding",
                    TankLease::Crewed(_) => "piloted",
                };
                format!("Tank {} {duty}", job.id.number())
            }
            Lost { job, reason } => loss_label(job.id, reason),
        })
    }
}

fn base_label(project: BaseProject, service: Option<BaseService>, tick: u64) -> String {
    use crate::bases::Support;
    use BasePhase::*;
    // Keep a loss legible while searching, but never label a replacement destroyed.
    if project.id.is_none()
        && project
            .last_loss_tick
            .is_some_and(|lost| tick.saturating_sub(lost) < 120)
    {
        return "Base destroyed".into();
    }
    let percent = (100. * project.progress()).floor() as u32;
    let prefix = project
        .owner
        .map_or_else(|| "Base".to_owned(), |p| format!("P{} base", p.index() + 1));
    match project.phase {
        WaitingForClaim => "Base awaits claim".into(),
        WaitingForSite(status) => match status {
            SiteStatus::Searching => format!("{prefix} · finding site"),
            SiteStatus::Occupied => format!("{prefix} · site occupied"),
            SiteStatus::WaitingForGround => format!("{prefix} · needs ground"),
        },
        Destroyed => "Base destroyed".into(),
        Neutral if project.complete => "Base · neutral".into(),
        Neutral => format!("Base {percent}% · neutral"),
        Unsupported => {
            let reason = match project.support {
                Some(Support::Tilted) => "tilted",
                Some(Support::Moving) => "moving",
                _ => "no support",
            };
            if project.complete {
                format!("{prefix} · {reason}")
            } else {
                format!("{prefix} {percent}% · {reason}")
            }
        }
        Settling if project.complete => format!("{prefix} · settling"),
        Settling => format!("{prefix} {percent}% · settling"),
        Building => format!("{prefix} · building {percent}%"),
        ClearanceBlocked => format!("{prefix} · obstructed"),
        Operational => {
            let note = match service.map(|s| s.status) {
                Some(CareStatus::Outside) => "walk in",
                Some(CareStatus::Aboard) => "ready",
                Some(CareStatus::OwnerOnly) => "owner only",
                Some(CareStatus::Healing) => "healing",
                Some(CareStatus::WaitingForEnergy) => "no energy",
                Some(CareStatus::FullHealth) => "full health",
                _ => "inactive",
            };
            format!("{prefix} · {note}")
        }
    }
}

fn claim_button(player: usize) -> &'static str {
    if player == 0 {
        "F / D-pad Up"
    } else {
        "Insert / D-pad Up"
    }
}

fn active_claim_prompt(
    player: usize,
    claim: &PlanetClaimObservation,
    claim_held: bool,
    pre_hand: bool,
) -> Option<HudPrompt> {
    use PlanetClaimStatus::*;
    let btn = claim_button(player);
    match claim.status {
        Lowering => Some(
            HudPrompt::new("Lowering enemy flag", format!("Keep holding {btn}"))
                .progress(claim.progress),
        ),
        Raising => Some(
            HudPrompt::new("Raising your flag", format!("Keep holding {btn}"))
                .progress(claim.progress),
        ),
        Contested => Some(
            HudPrompt::warning("Planet contested", claim.status.label()).progress(claim.progress),
        ),
        OpposingSurfaceForces if !pre_hand || claim_held || claim.progress > 0.0 => Some(
            HudPrompt::warning("Opposing surface forces", claim.status.label())
                .progress(claim.progress),
        ),
        ApproachFlag if claim_held => Some(HudPrompt::new(
            "Lower the enemy flag",
            format!("Walk to the flag · Hold {btn}"),
        )),
        NeedSupport | NeedBalance | NeedSettle if claim_held => {
            Some(HudPrompt::new("Claim this planet", claim.status.label()))
        }
        _ => None,
    }
}

fn passive_claim_prompt(player: usize, claim: &PlanetClaimObservation) -> Option<HudPrompt> {
    use PlanetClaimStatus::*;
    let btn = claim_button(player);
    match claim.status {
        Ready => {
            let title = if claim.flag.is_some() {
                "Lower enemy flag"
            } else {
                "Claim this planet"
            };
            Some(HudPrompt::new(title, format!("Hold {btn}")))
        }
        ApproachFlag => Some(HudPrompt::new(
            "Lower the enemy flag",
            format!("Walk to the flag · Hold {btn}"),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_priorities_keep_blocked_rebuilds_visible_and_clear_completed_claims() {
        let mut state = SurfaceSortieScenario::init_expedition(42, 1);
        state.pilots[0].controls_armed = true;
        let mut o = state.observation(0);
        o.location = PilotLocation::OnFoot;
        o.ship_available = false;
        o.controls_armed = true;
        let r = o.recovery.as_mut().unwrap();
        r.status = SurfaceRecoveryStatus::ClearanceBlocked;
        r.rebuild_progress = 1.0;
        o.planet_claim.as_mut().unwrap().status = PlanetClaimStatus::Secured;
        for _ in 0..10 {
            let prompt = state.hud_prompt(0, &o).unwrap();
            assert_eq!(prompt.title, "Rebuild blocked");
            assert_eq!(prompt.detail, "Move to clear ground");
            assert_eq!(prompt.progress, Some(1.0));
            assert!(prompt.warning);
        }
        o.recovery.as_mut().unwrap().status = SurfaceRecoveryStatus::NeedOwnedPlanet;
        o.planet_claim.as_mut().unwrap().status = PlanetClaimStatus::Raising;
        o.planet_claim.as_mut().unwrap().progress = 0.4;
        assert_eq!(state.hud_prompt(0, &o).unwrap().title, "Raising your flag");
        assert_eq!(state.hud_prompt(0, &o).unwrap().progress, Some(0.4));
        o.planet_claim.as_mut().unwrap().status = PlanetClaimStatus::Secured;
        // Not near the hatch: no permanent "secured" or tutorial panel.
        o.position += Vec2::X * 100.0;
        assert_eq!(state.hud_prompt(0, &o), None);
    }

    #[test]
    fn flight_is_quiet_and_landing_transfer_and_scuttle_are_contextual() {
        let state = SurfaceSortieScenario::init_expedition(42, 1);
        let mut o = state.observation(0);
        o.controls_armed = true;
        o.last_transfer = TransferResult::ShipNotSettled;
        o.landing.phase = LandingPhase::Flying;
        assert_eq!(state.hud_prompt(0, &o), None);
        for (phase, title) in [
            (LandingPhase::Assisted, "Landing assist"),
            (LandingPhase::Settling, "Settling"),
            (LandingPhase::Landed, "Landed"),
        ] {
            o.landing.phase = phase;
            assert_eq!(state.hud_prompt(0, &o).unwrap().title, title);
        }
        o.recovery.as_mut().unwrap().scuttle_progress = 0.5;
        assert_eq!(state.hud_prompt(0, &o).unwrap().title, "Scuttling ship");
        o.controls_armed = false;
        assert_eq!(state.hud_prompt(0, &o).unwrap().title, "Release controls");
    }

    #[test]
    fn attempted_transfer_gets_feedback_but_does_not_leave_a_stale_panel() {
        let mut state = SurfaceSortieScenario::init_expedition(42, 1);
        let mut o = state.observation(0);
        o.controls_armed = true;
        o.landing.phase = LandingPhase::Flying;
        o.last_transfer = TransferResult::ShipNotSettled;
        state.pilots[0].last_transfer_tick = Some(o.tick);
        assert_eq!(state.hud_prompt(0, &o).unwrap().title, "Not landed yet");
        o.tick += 179;
        assert!(state.hud_prompt(0, &o).is_some());
        o.tick += 1;
        assert_eq!(state.hud_prompt(0, &o), None);
    }

    #[test]
    fn readouts_follow_the_active_body_without_mutating_the_simulation() {
        let mut state = SurfaceSortieScenario::init_expedition(42, 1);
        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..240 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        let ship = state.player_hud(0);
        assert_eq!(ship.mode, "SHIP");
        assert_eq!(ship.health.label, "Hull");
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceSortieAction {
                interact_held: true,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        assert_eq!(state.location(0), PilotLocation::OnFoot);
        let before = SurfaceSortieScenario::observe(&state);
        let foot = state.player_hud(0);
        assert_eq!(foot.mode, "ON FOOT");
        assert_eq!(foot.health.label, "Pilot");
        assert_eq!(foot.rounds_loaded, None);
        assert_eq!(
            SurfaceSortieScenario::observe(&state).payload,
            before.payload
        );
        state.world.ships[0].dead = true;
        assert_eq!(state.player_hud(0).note, "Ship lost");

        let mut state = SurfaceSortieScenario::init_material_match(42);
        state.world.ships[0].change_to_escape_pod();
        state.world.ships[0].life = 45.0;
        state.pilots[0].vitals.as_mut().unwrap().health = 73.0;
        let pod = state.player_hud(0);
        assert_eq!(pod.mode, "POD");
        assert_eq!(pod.health.label, "Pod hull");
        assert_eq!(pod.health.fraction, 0.45);
        assert_eq!(pod.note, "Pilot 73% · protected");
        assert_eq!(pod.rounds_loaded, None);
    }

    #[test]
    fn eliminated_viewer_spectates_living_teammate_then_leading_contender() {
        let mut team = SurfaceSortieScenario::init_material_match_roster(
            11,
            crate::surface_sortie::MatchRoster::two_vs_two(),
        );
        assert!(team.has_teams());
        assert_eq!(team.spectate_target(0), None);
        assert_eq!(team.player_hud_for_viewer(0).side, Some(1));
        assert_eq!(team.player_hud_for_viewer(0).spectating_for, None);

        // Give Side 2 (seat 2) an extra planet, then eliminate seat 0.
        // Seat 0 should still spectate its living teammate (seat 1) first.
        team.world.planets[0].owner_id = Some(2);
        team.pilots[0].vitals.as_mut().unwrap().death_tick = Some(10);
        assert_eq!(team.spectate_target(0), Some(1));
        let spectating = team.player_hud_for_viewer(0);
        assert_eq!(spectating.player, 1);
        assert_eq!(spectating.side, Some(1));
        assert_eq!(spectating.spectating_for, Some(0));

        // Once seat 1 is also eliminated, seat 0 follows the leading living contender (seat 2).
        team.pilots[1].vitals.as_mut().unwrap().death_tick = Some(20);
        assert_eq!(team.spectate_target(0), Some(2));
        let enemy_view = team.player_hud_for_viewer(0);
        assert_eq!(enemy_view.player, 2);
        assert_eq!(enemy_view.side, Some(2));
        assert_eq!(enemy_view.spectating_for, Some(0));

        // In 4-player FFA, team badge is absent and eliminated seat 0 follows the leading contender.
        let mut ffa = SurfaceSortieScenario::init_material_match_roster(
            11,
            crate::surface_sortie::MatchRoster::free_for_all(4),
        );
        assert!(!ffa.has_teams());
        assert_eq!(ffa.player_hud_for_viewer(0).side, None);
        ffa.world.planets[0].owner_id = Some(3);
        ffa.pilots[0].vitals.as_mut().unwrap().death_tick = Some(15);
        assert_eq!(ffa.spectate_target(0), Some(3));
        let ffa_view = ffa.player_hud_for_viewer(0);
        assert_eq!(ffa_view.player, 3);
        assert_eq!(ffa_view.side, None);
        assert_eq!(ffa_view.spectating_for, Some(0));
    }

    #[test]
    fn triggered_claim_prompts_show_hold_hint_and_prioritize_active_progress() {
        let mut state = SurfaceSortieScenario::init_expedition(42, 2);
        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..240 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        SurfaceSortieScenario::step(
            &mut state,
            &[
                SurfaceSortieAction {
                    interact_held: true,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_1),
                SurfaceSortieAction {
                    interact_held: true,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_2),
            ],
            dt,
        );
        // Release controls and settle on foot without holding claim: standing
        // at the ship hatch on unclaimed ground shows the combined claim + board hint.
        let neutral = [
            SurfaceSortieAction::default().encode(PlayerId::PLAYER_1),
            SurfaceSortieAction::default().encode(PlayerId::PLAYER_2),
        ];
        for _ in 0..45 {
            SurfaceSortieScenario::step(&mut state, &neutral, dt);
        }
        let hatch_prompt = state.player_hud(0).prompt.unwrap();
        assert_eq!(hatch_prompt.title, "Claim this planet");
        assert!(hatch_prompt.detail.contains("Hold F / D-pad Up"));
        assert!(hatch_prompt.detail.contains("to board"));

        // Away from the ship hatch: passive Ready shows Hold F / Insert, while
        // NeedSettle without claim_held stays quiet so walking/pausing is clean.
        state.world.ships[0].dead = true;
        state.world.ships[1].dead = true;
        let mut o = state.observation(0);
        o.recovery.as_mut().unwrap().status = SurfaceRecoveryStatus::NeedOwnedPlanet;
        let flag_pos = o.position;
        {
            let claim = o.planet_claim.as_mut().unwrap();
            claim.status = PlanetClaimStatus::Ready;
            claim.flag = None;
        }
        state.pilots[0].input.claim_held = false;
        let ready = state.hud_prompt(0, &o).unwrap();
        assert_eq!(ready.title, "Claim this planet");
        assert_eq!(ready.detail, "Hold F / D-pad Up");

        o.planet_claim.as_mut().unwrap().flag = Some(PlanetFlagObservation {
            player: PlayerId::PLAYER_2,
            position: flag_pos,
            normal: Vec2::Y,
            raised_fraction: 1.0,
        });
        let lower = state.hud_prompt(0, &o).unwrap();
        assert_eq!(lower.title, "Lower enemy flag");
        assert_eq!(lower.detail, "Hold F / D-pad Up");

        o.planet_claim.as_mut().unwrap().status = PlanetClaimStatus::NeedSettle;
        assert_eq!(state.hud_prompt(0, &o), None);
        state.pilots[0].input.claim_held = true;
        let held_settle = state.hud_prompt(0, &o).unwrap();
        assert_eq!(held_settle.title, "Claim this planet");
        assert_eq!(held_settle.detail, "stand still to claim");

        {
            let claim = o.planet_claim.as_mut().unwrap();
            claim.status = PlanetClaimStatus::Lowering;
            claim.progress = 0.35;
        }
        let lowering = state.hud_prompt(0, &o).unwrap();
        assert_eq!(lowering.title, "Lowering enemy flag");
        assert_eq!(lowering.detail, "Keep holding F / D-pad Up");
        assert_eq!(lowering.progress, Some(0.35));

        {
            let claim = o.planet_claim.as_mut().unwrap();
            claim.status = PlanetClaimStatus::Raising;
            claim.progress = 0.60;
        }
        let raising = state.hud_prompt(0, &o).unwrap();
        assert_eq!(raising.title, "Raising your flag");
        assert_eq!(raising.detail, "Keep holding F / D-pad Up");
        assert_eq!(raising.progress, Some(0.60));

        // P2 shows Insert / D-pad Up instead of F.
        let mut o2 = state.observation(1);
        o2.recovery.as_mut().unwrap().status = SurfaceRecoveryStatus::NeedOwnedPlanet;
        let c2 = o2.planet_claim.as_mut().unwrap();
        c2.status = PlanetClaimStatus::Ready;
        c2.flag = None;
        let p2_ready = state.hud_prompt(1, &o2).unwrap();
        assert_eq!(p2_ready.detail, "Hold Insert / D-pad Up");
    }
}
