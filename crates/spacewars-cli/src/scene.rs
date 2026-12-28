//! Live scene inspection (`scene state`), brain hot-swap (`scene brain`),
//! executive goal leases (`scene direct`, `scene clear`), and predicate
//! synchronization (`scene wait`) CLI subcommands.

use std::time::{Duration, Instant};

use clap::{ArgGroup, Subcommand, ValueEnum};
use spacewars_control::{
    ControlClient, DirectorDirective, DirectorEmote, DirectorGoal, DirectorTarget,
    SceneActorController, SceneBrainRequest, SceneBrainResult, SceneClearRequest, SceneClearResult,
    SceneDirectRequest, SceneDirectResult, SceneSayRequest, SceneSayResult, SceneState,
    SceneStatePredicate, SpeechBubbleStyle,
};

use super::{CliError, control_error, human_error, parse_timeout};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ControllerArg {
    Human,
    C3,
    Scripted,
}

impl From<ControllerArg> for SceneActorController {
    fn from(value: ControllerArg) -> Self {
        match value {
            ControllerArg::Human => Self::Human,
            ControllerArg::C3 => Self::C3,
            ControllerArg::Scripted => Self::Scripted,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum SceneCommand {
    /// Inspect the active scenario's actors, goals, and world summary in meters.
    State {
        /// Emit the versioned scene snapshot as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Hot-swap a live actor's brain without restarting the scenario.
    Brain {
        /// Stable actor ID (e.g. clock.duck, clock.crow, clock.crow:0,
        /// clock.tank:0, spacewars.ship:1, spacewars.pilot:0,
        /// spaceling_lab.spaceling).
        actor: String,
        /// Brain specifier: a C3 slug, file path, builtin[:<slug>], roster,
        /// mix, scripted, or human.
        brain: String,
        /// Reject the swap if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the swap.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Lease a bounded-TTL high-level executive goal to a live actor.
    Direct {
        /// Stable actor ID (e.g. clock.duck, clock.crow, clock.crow:0,
        /// clock.tank:0, clock.lamp:left, clock.lamp:right, spacewars.ship:0,
        /// spacewars.pilot:0, spaceling_lab.spaceling).
        actor: String,
        /// Executive directive (go_to, follow, hold, engage, land_on, escort,
        /// perch, peck, exit, dwell, grip, board_ship, exit_ship, emote).
        directive: String,
        /// Optional semantic or coordinate target: point(x,y), actor(id),
        /// planet(id), nearest_unowned, digit(slot), exit(left|right|auto), self.
        target: Option<String>,
        /// Lease time-to-live (bounded between 100ms and 300s).
        #[arg(long, default_value = "5s", value_parser = parse_timeout)]
        ttl: Duration,
        /// Allow firing weapons while executing this lease.
        #[arg(long, conflicts_with = "weapons_hold")]
        weapons_free: bool,
        /// Hold fire while executing this lease.
        #[arg(long, conflicts_with = "weapons_free")]
        weapons_hold: bool,
        /// Arrival tolerance in canonical Spacewars meters.
        #[arg(long)]
        arrival_radius: Option<f32>,
        /// Standoff distance in canonical Spacewars meters (for follow/escort/perch).
        #[arg(long)]
        stand_off: Option<f32>,
        /// Optional target to face while holding, dwelling, perching, pecking, or emoting.
        #[arg(long)]
        face: Option<String>,
        /// Optional physical emote beat (`hop`, `dive`, `flap`, `look`) for `emote`.
        #[arg(long)]
        emote: Option<String>,
        /// Optional spotlight narrow factor (`0.0..=1.0`, for `clock.lamp:left|right`).
        #[arg(long)]
        narrow: Option<f32>,
        /// Optional spotlight brightness (`0.0..=1.2`, for `clock.lamp:left|right`).
        #[arg(long)]
        brightness: Option<f32>,
        /// Reject the directive if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the directive.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Display (or clear) an ephemeral speech or thought bubble above a live actor.
    Say {
        /// Stable actor ID (e.g. clock.duck, clock.crow:0, spacewars.pilot:0).
        actor: String,
        /// Speech text (up to 120 chars). Omit or pass `--clear` to dismiss the bubble.
        text: Option<String>,
        /// Bubble duration (bounded between 300ms and 30s).
        #[arg(long, default_value = "4s", value_parser = parse_timeout)]
        ttl: Duration,
        /// Visual bubble style (`speech`, `thought`, `shout`).
        #[arg(long, default_value = "speech")]
        style: String,
        /// Clear any active bubble on this actor.
        #[arg(long)]
        clear: bool,
        /// Reject the request if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the bubble.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Clear active director lease(s) immediately so actors return to autonomy.
    Clear {
        /// Optional actor ID or prefix (e.g. clock.duck, clock.crow). Omit to clear all leases.
        actor: Option<String>,
        /// Reject the clear if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the clear.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Poll `scene state` until all supplied conditions match.
    #[command(group(
        ArgGroup::new("condition")
            .required(true)
            .multiple(true)
            .args([
                "scenario",
                "actor",
                "posture",
                "controller",
                "brain",
                "event",
                "event_idle",
                "planet_owner",
                "match_over",
                "lease_id",
                "lease_status",
                "tick_after",
            ])
    ))]
    Wait {
        /// Match this active scenario ID.
        #[arg(long)]
        scenario: Option<String>,
        /// Match an actor by exact ID or prefix (e.g. clock.duck, clock.crow,
        /// spacewars.ship:0).
        #[arg(long)]
        actor: Option<String>,
        /// Match actor posture (e.g. grounded, airborne, landed, flying,
        /// perched, aboard, dead).
        #[arg(long)]
        posture: Option<String>,
        /// Match actor controller (human, c3, scripted).
        #[arg(long, value_enum)]
        controller: Option<ControllerArg>,
        /// Match actor's active brain label or slug.
        #[arg(long)]
        brain: Option<String>,
        /// Match active Clock event kind (e.g. duck, crow, tanks).
        #[arg(long)]
        event: Option<String>,
        /// Match Clock idle lifecycle with no active timed event.
        #[arg(long)]
        event_idle: bool,
        /// Match Spacewars planet ownership as `<planet_id>:<seat|neutral>`
        /// (for example `0:1` or `1:neutral`).
        #[arg(long, value_parser = parse_planet_owner)]
        planet_owner: Option<(usize, Option<usize>)>,
        /// Match match-over status (`--match-over` or `--match-over false`).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        match_over: Option<bool>,
        /// Match an actor's monotonic director lease ID.
        #[arg(long)]
        lease_id: Option<u64>,
        /// Match an actor's director lease status (e.g. active, arrived).
        #[arg(long)]
        lease_status: Option<String>,
        /// Wait until scene simulation tick exceeds this value.
        #[arg(long)]
        tick_after: Option<u64>,
        /// Fail with stale-revision if the scenario instance changes while waiting.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait.
        #[arg(long, default_value = "10s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the matched scene state or structured timeout failure as JSON.
        #[arg(long)]
        json: bool,
    },
}

fn parse_planet_owner(raw: &str) -> Result<(usize, Option<usize>), String> {
    let Some((planet_str, owner_str)) = raw.split_once(':') else {
        return Err(format!(
            "invalid planet owner {raw:?}; expected <planet_id>:<seat|neutral>"
        ));
    };
    let planet: usize = planet_str
        .parse()
        .map_err(|_| format!("invalid planet id {planet_str:?} in {raw:?}"))?;
    let owner =
        if owner_str.eq_ignore_ascii_case("neutral") || owner_str.eq_ignore_ascii_case("none") {
            None
        } else {
            let seat: usize = owner_str
                .parse()
                .map_err(|_| format!("invalid owner seat {owner_str:?} in {raw:?}"))?;
            Some(seat)
        };
    Ok((planet, owner))
}

fn deadline(timeout: Duration) -> Result<Instant, CliError> {
    Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| human_error("timeout is too large"))
}

pub fn run(client: &ControlClient, command: SceneCommand) -> Result<(), CliError> {
    match command {
        SceneCommand::State { json } => {
            let state = client
                .scene_state_before(deadline(Duration::from_secs(3))?)
                .map_err(|e| control_error(e, json))?;
            print_state(&state, json)
        }
        SceneCommand::Brain {
            actor,
            brain,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let deadline = deadline(timeout)?;
            let mut request = SceneBrainRequest::new(actor, brain);
            request.expected_scenario_revision = expect_scenario_revision;
            let result = client
                .scene_brain_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_brain_result(&result, json)
        }
        SceneCommand::Direct {
            actor,
            directive,
            target,
            ttl,
            weapons_free,
            weapons_hold,
            arrival_radius,
            stand_off,
            face,
            emote,
            narrow,
            brightness,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let parsed_directive = DirectorDirective::parse(&directive).map_err(human_error)?;
            let parsed_target = match target {
                Some(raw) => DirectorTarget::parse(&raw).map_err(human_error)?,
                None => parsed_directive.default_target().ok_or_else(|| {
                    human_error(format!(
                        "directive {:?} requires an explicit target (e.g. point(x,y), actor(id), planet(id), digit(slot))",
                        parsed_directive.as_str()
                    ))
                })?,
            };
            let ttl_ms = u32::try_from(ttl.as_millis())
                .map_err(|_| human_error("ttl exceeds maximum supported duration"))?;
            let mut goal = DirectorGoal::new(parsed_directive, parsed_target, ttl_ms);
            goal.weapons_free = if weapons_free {
                Some(true)
            } else if weapons_hold {
                Some(false)
            } else {
                None
            };
            goal.arrival_radius = arrival_radius;
            goal.stand_off = stand_off;
            goal.face = face
                .as_deref()
                .map(DirectorTarget::parse)
                .transpose()
                .map_err(human_error)?;
            goal.emote = emote
                .as_deref()
                .map(DirectorEmote::parse)
                .transpose()
                .map_err(human_error)?;
            goal.narrow = narrow;
            goal.brightness = brightness;
            goal.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let mut request = SceneDirectRequest::new(actor, goal);
            request.expected_scenario_revision = expect_scenario_revision;
            let result = client
                .scene_direct_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_direct_result(&result, json)
        }
        SceneCommand::Say {
            actor,
            text,
            ttl,
            style,
            clear,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let parsed_style = SpeechBubbleStyle::parse(&style).map_err(human_error)?;
            let final_text = if clear {
                String::new()
            } else {
                text.unwrap_or_default()
            };
            let ttl_ms = u32::try_from(ttl.as_millis())
                .map_err(|_| human_error("ttl exceeds maximum supported duration"))?;
            let mut request = SceneSayRequest::new(actor, final_text, ttl_ms);
            request.style = parsed_style;
            request.expected_scenario_revision = expect_scenario_revision;
            request.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let result = client
                .scene_say_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_say_result(&result, json)
        }
        SceneCommand::Clear {
            actor,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let deadline = deadline(timeout)?;
            let mut request = SceneClearRequest::new(actor);
            request.expected_scenario_revision = expect_scenario_revision;
            let result = client
                .scene_clear_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_clear_result(&result, json)
        }
        SceneCommand::Wait {
            scenario,
            actor,
            posture,
            controller,
            brain,
            event,
            event_idle,
            planet_owner,
            match_over,
            lease_id,
            lease_status,
            tick_after,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let predicate = SceneStatePredicate {
                scenario_revision: expect_scenario_revision,
                scenario,
                actor,
                posture,
                controller: controller.map(SceneActorController::from),
                brain,
                event_kind: event,
                event_idle,
                planet_owner,
                match_over,
                lease_id,
                lease_status,
                tick_after,
            };
            let state = client
                .wait_for_scene_state(&predicate, timeout)
                .map_err(|e| control_error(e, json))?;
            print_state(&state, json)
        }
    }
}

fn print_state(state: &SceneState, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", state.to_json().map_err(human_error)?);
        return Ok(());
    }
    print!("{}", format_state_human(state));
    Ok(())
}

fn print_brain_result(result: &SceneBrainResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    println!(
        "Swapped {}: controller={} brain={}{}",
        result.actor,
        result.controller,
        result.brain.as_deref().unwrap_or("none"),
        result
            .note
            .as_deref()
            .map_or_else(String::new, |note| format!(" ({note})"))
    );
    Ok(())
}

fn print_direct_result(result: &SceneDirectResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    println!(
        "Directed {}: #{} {}({}) status={} remaining={}ms{}",
        result.actor,
        result.lease.lease_id,
        result.lease.directive,
        result.lease.target,
        result.lease.status,
        result.lease.remaining_ms,
        result
            .note
            .as_deref()
            .map_or_else(String::new, |note| format!(" ({note})"))
    );
    Ok(())
}

fn print_clear_result(result: &SceneClearResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    if result.cleared.is_empty() {
        println!("Cleared 0 active leases");
    } else {
        println!("Cleared leases: {}", result.cleared.join(", "));
    }
    Ok(())
}

fn print_say_result(result: &SceneSayResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    match &result.text {
        Some(text) => println!(
            "Speech on {} [{} {}ms]: {:?}",
            result.actor, result.style, result.ttl_ms, text
        ),
        None => println!("Cleared speech bubble on {}", result.actor),
    }
    Ok(())
}

fn format_state_human(state: &SceneState) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Scenario: {} (rev {}, tick {}, paused={}, game_over={})",
        state.scenario, state.scenario_revision, state.tick, state.paused, state.game_over
    );
    if let Some(clock) = &state.clock {
        let _ = writeln!(
            out,
            "Clock: time={} theme={} lifecycle={} event={} phase={}",
            clock.time_label.as_deref().unwrap_or("--:--"),
            clock.theme,
            clock.lifecycle,
            clock.event_kind.as_deref().unwrap_or("none"),
            clock.phase.as_deref().unwrap_or("none"),
        );
        let _ = writeln!(
            out,
            "Brains: duck={} crow={} tank={}",
            clock.configured_brains.duck,
            clock.configured_brains.crow,
            clock.configured_brains.tank,
        );
        if clock.floor_y.is_some() || clock.duck_exit_side.is_some() {
            let mut stage_parts = Vec::new();
            if let Some(floor_y) = clock.floor_y {
                stage_parts.push(format!("floor_y={floor_y:.1}"));
            }
            if let Some(exit_side) = &clock.duck_exit_side {
                stage_parts.push(format!("duck_exit={exit_side}"));
            }
            if let Some(perches) = &clock.digit_perches {
                let summary: Vec<String> = perches
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| p.map(|p| format!("d{i}=({:.1},{:.1})", p[0], p[1])))
                    .collect();
                if !summary.is_empty() {
                    stage_parts.push(format!("perches=[{}]", summary.join(" ")));
                }
            }
            let _ = writeln!(out, "Stage: {}", stage_parts.join(" "));
        }
    }
    if let Some(sw) = &state.spacewars {
        let score_parts: Vec<String> = sw
            .scores
            .iter()
            .map(|s| {
                format!(
                    "P{}(side {}, planets={}, {})",
                    s.seat + 1,
                    s.side + 1,
                    s.owned_planets,
                    if s.alive { "alive" } else { "dead" }
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "Spacewars: planets={} scores=[{}] match_over={}{}",
            sw.planets.len(),
            score_parts.join(", "),
            sw.match_over,
            sw.winner
                .as_deref()
                .map_or_else(String::new, |w| format!(" winner={w:?}"))
        );
    }
    if state.actors.is_empty() {
        let _ = writeln!(out, "Actors: none");
    } else {
        let _ = writeln!(out, "Actors ({}):", state.actors.len());
        for actor in &state.actors {
            let mut details = format!(
                "  {} [{}] pos=({:.1}, {:.1}) vel=({:.1}, {:.1}) posture={} ctrl={}",
                actor.id,
                actor.kind,
                actor.pos[0],
                actor.pos[1],
                actor.vel[0],
                actor.vel[1],
                actor.posture,
                actor.controller,
            );
            if let Some(brain) = &actor.brain {
                let _ = write!(details, " brain={brain}");
            }
            if let Some(facing) = &actor.facing {
                let _ = write!(details, " facing={facing}");
            }
            if let Some(saying) = &actor.saying {
                let _ = write!(details, " saying={saying:?}");
            }
            if let Some(health) = actor.health {
                let _ = write!(details, " hp={:.0}%", health * 100.0);
            }
            if let Some(energy) = actor.energy {
                let _ = write!(details, " energy={:.0}%", energy * 100.0);
            }
            if let Some(goal) = &actor.current_goal {
                let _ = write!(details, " goal={}", goal.kind);
                if let Some(pos) = goal.pos {
                    let _ = write!(details, "@({:.1},{:.1})", pos[0], pos[1]);
                }
            }
            if let Some(lease) = &actor.lease {
                let _ = write!(
                    details,
                    " lease=#{}:{}({})[{} {}ms]",
                    lease.lease_id, lease.directive, lease.target, lease.status, lease.remaining_ms
                );
            }
            let _ = writeln!(out, "{details}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Args, Command};
    use clap::Parser;
    use spacewars_control::{
        SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorKind, SceneClockBrainConfig,
        SceneClockSummary,
    };

    #[test]
    fn parses_scene_state_brain_and_wait_cli_arguments() {
        let args = Args::try_parse_from(["spacewars-cli", "scene", "state", "--json"]).unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::State { json: true }
            }
        ));

        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "brain",
            "clock.duck",
            "duck-champion",
            "--expect-scenario-revision",
            "7",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Brain {
                    ref actor,
                    ref brain,
                    expect_scenario_revision: Some(7),
                    json: true,
                    ..
                }
            } if actor == "clock.duck" && brain == "duck-champion"
        ));

        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "wait",
            "--actor",
            "spacewars.ship:0",
            "--posture",
            "landed",
            "--controller",
            "c3",
            "--planet-owner",
            "1:neutral",
            "--match-over",
            "--lease-id",
            "4",
            "--lease-status",
            "arrived",
            "--timeout",
            "5s",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Wait {
                    ref actor,
                    ref posture,
                    controller: Some(ControllerArg::C3),
                    planet_owner: Some((1, None)),
                    match_over: Some(true),
                    lease_id: Some(4),
                    ref lease_status,
                    ..
                }
            } if actor.as_deref() == Some("spacewars.ship:0")
                && posture.as_deref() == Some("landed")
                && lease_status.as_deref() == Some("arrived")
        ));

        // `scene wait` requires at least one condition.
        assert!(Args::try_parse_from(["spacewars-cli", "scene", "wait"]).is_err());

        // `scene direct` with explicit target and flags.
        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "direct",
            "spacewars.ship:0",
            "land_on",
            "nearest_unowned",
            "--ttl",
            "8s",
            "--weapons-hold",
            "--arrival-radius",
            "6.5",
            "--expect-scenario-revision",
            "3",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Direct {
                    ref actor,
                    ref directive,
                    ref target,
                    weapons_free: false,
                    weapons_hold: true,
                    arrival_radius: Some(6.5),
                    expect_scenario_revision: Some(3),
                    json: true,
                    ..
                }
            } if actor == "spacewars.ship:0"
                && directive == "land_on"
                && target.as_deref() == Some("nearest_unowned")
        ));

        // `--weapons-free` and `--weapons-hold` are mutually exclusive.
        assert!(
            Args::try_parse_from([
                "spacewars-cli",
                "scene",
                "direct",
                "clock.tank:0",
                "engage",
                "actor(clock.tank:1)",
                "--weapons-free",
                "--weapons-hold",
            ])
            .is_err()
        );

        // `scene clear` with and without actor.
        let args = Args::try_parse_from(["spacewars-cli", "scene", "clear"]).unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Clear { actor: None, .. }
            }
        ));
        let args =
            Args::try_parse_from(["spacewars-cli", "scene", "clear", "clock.crow", "--json"])
                .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Clear {
                    ref actor,
                    json: true,
                    ..
                }
            } if actor.as_deref() == Some("clock.crow")
        ));
        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "say",
            "clock.duck",
            "Hey crow!",
            "--ttl",
            "3s",
            "--style",
            "shout",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Say {
                    ref actor,
                    ref text,
                    ref style,
                    clear: false,
                    json: true,
                    ..
                }
            } if actor == "clock.duck" && text.as_deref() == Some("Hey crow!") && style == "shout"
        ));

        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "direct",
            "clock.lamp:left",
            "follow",
            "actor(clock.duck)",
            "--narrow",
            "0.9",
            "--brightness",
            "1.1",
            "--face",
            "actor(clock.crow:0)",
            "--emote",
            "hop",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Direct {
                    ref actor,
                    narrow: Some(0.9),
                    brightness: Some(1.1),
                    ref face,
                    ref emote,
                    ..
                }
            } if actor == "clock.lamp:left"
                && face.as_deref() == Some("actor(clock.crow:0)")
                && emote.as_deref() == Some("hop")
        ));
    }

    #[test]
    fn formats_human_scene_summary_cleanly() {
        let state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 3,
            tick: 240,
            paused: false,
            game_over: false,
            clock: Some(SceneClockSummary {
                time_label: Some("12:34:56".into()),
                theme: "normal".into(),
                lifecycle: "active".into(),
                event_kind: Some("duck".into()),
                phase: Some("running".into()),
                arena_bounds: [-70.0, -40.0, 70.0, 40.0],
                floor_y: Some(-40.0),
                duck_exit_side: Some("right".into()),
                digit_perches: Some(vec![Some([-48.0, 17.6]), None, None, None]),
                digits: Vec::new(),
                active_visitors: vec!["duck".into()],
                configured_brains: SceneClockBrainConfig {
                    duck: "duck-champion".into(),
                    crow: "mix".into(),
                    tank: "scripted".into(),
                },
            }),
            spacewars: None,
            actors: vec![SceneActor {
                id: "clock.duck".into(),
                kind: SceneActorKind::Duck,
                seat: None,
                pos: [1.5, -35.0],
                vel: [3.2, 0.0],
                posture: "grounded".into(),
                health: None,
                energy: Some(0.85),
                controller: SceneActorController::C3,
                brain: Some("duck-champion".into()),
                facing: Some("right".into()),
                saying: Some("Quack!".into()),
                current_goal: None,
                lease: None,
            }],
        };
        let rendered = format_state_human(&state);
        assert!(rendered.contains("Scenario: clock (rev 3, tick 240"));
        assert!(rendered.contains("Stage: floor_y=-40.0 duck_exit=right"));
        assert!(rendered.contains("clock.duck [duck]"));
        assert!(rendered.contains("brain=duck-champion"));
        assert!(rendered.contains("facing=right"));
        assert!(rendered.contains("saying=\"Quack!\""));
        assert!(rendered.contains("energy=85%"));
    }
}
