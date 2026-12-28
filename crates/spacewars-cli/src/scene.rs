//! Live scene inspection (`scene state`), brain hot-swap (`scene brain`), and
//! predicate synchronization (`scene wait`) CLI subcommands.

use std::time::{Duration, Instant};

use clap::{ArgGroup, Subcommand, ValueEnum};
use spacewars_control::{
    ControlClient, SceneActorController, SceneBrainRequest, SceneBrainResult, SceneState,
    SceneStatePredicate,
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
                    " lease={}({})[{} {}ms]",
                    lease.directive, lease.target, lease.status, lease.remaining_ms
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
                    ..
                }
            } if actor.as_deref() == Some("spacewars.ship:0")
                && posture.as_deref() == Some("landed")
        ));

        // `scene wait` requires at least one condition.
        assert!(Args::try_parse_from(["spacewars-cli", "scene", "wait"]).is_err());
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
                current_goal: None,
                lease: None,
            }],
        };
        let rendered = format_state_human(&state);
        assert!(rendered.contains("Scenario: clock (rev 3, tick 240"));
        assert!(rendered.contains("clock.duck [duck]"));
        assert!(rendered.contains("brain=duck-champion"));
        assert!(rendered.contains("energy=85%"));
    }
}
