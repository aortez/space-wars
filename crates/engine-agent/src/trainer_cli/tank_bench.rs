//! Paired, read-only trials of one frozen champion. Each seat gets fresh memory.
mod shots;
use super::{OutputFormat, remote_champion, resolve_brain_library};
use clap::Args;
use engine_agent::creature_brains::{LiveCreatureDriver, load_spec};
use engine_common::{
    ClockDuckOutcome, ClockTankBrainMode, ClockTankCoursePattern, CreatureTask,
    brain_controls::{BodyProfile, TankControls},
};
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use rayon::prelude::*;
use scenario_clock::tank_training::{TankCase, TankDriver, TankEpisode, VISIT_TICKS};
use scenario_scorched_earth::{
    CpuPolicy, FIXED_HZ, ScorchedConfig, ScorchedScenario, ScorchedState,
    pilot::{TANK_BODY_LENGTH, TankHistory},
};
use serde::Serialize;
use shots::Gunnery;
use std::{collections::BTreeMap, fmt::Write, fs::File, path::PathBuf, time::Duration};

#[derive(Debug, Args)]
pub(crate) struct Options {
    /// Saved tank slug or path. With --remote, a run name, queue label or '#44'.
    #[arg(long)]
    brain: String,
    /// Fetch the current champion once, without installing it or editing the run.
    #[arg(long, conflicts_with = "library")]
    remote: Option<String>,
    #[arg(long)]
    library: Option<PathBuf>,
    /// Comma-separated seeds. Defaults to 20 spaced hill seeds or 40 Clock layouts.
    #[arg(long, value_delimiter = ',')]
    seeds: Vec<u64>,
    /// Scorched Earth time limit in seconds per duel.
    #[arg(long, default_value_t=60, value_parser=clap::value_parser!(u32).range(1..=3600))]
    seconds: u32,
    /// Allow the scripted opponent to open fire immediately from either seat.
    #[arg(long)]
    both_ready: bool,
    /// Play Clock's 25-second digits and duel trials, using their own seeded opponents.
    #[arg(long, conflicts_with_all=["seconds", "both_ready"])]
    clock: bool,
    /// Play 25-second trials on level ground, on hills and behind digits or pines.
    #[arg(long, conflicts_with_all=["seconds", "both_ready", "clock"])]
    range: bool,
    /// Test two-stop patrols in both orders from each starting seat.
    #[arg(long, conflicts_with_all=["seconds", "both_ready", "clock", "range"])]
    patrol: bool,
    #[command(flatten)]
    sensors: SensorTest,
    #[arg(long, default_value_t=2, value_parser=clap::value_parser!(u32).range(1..=64))]
    workers: u32,
    #[arg(long, value_enum, default_value_t=OutputFormat::Table)]
    format: OutputFormat,
    /// Save every paired result and the exact genome ID for later comparison.
    #[arg(long)]
    json_out: Option<PathBuf>,
}

#[derive(Debug, Args, Default, Clone, Copy, PartialEq, Serialize)]
struct SensorTest {
    /// Mask only the fine vertical channel for this benchmark.
    #[arg(long)]
    without_height: bool,
    /// Mask only the fine horizontal goal channel.
    #[arg(long)]
    without_near_x: bool,
    /// Mask only recent own impact coordinates and age for this benchmark.
    #[arg(long)]
    without_impact: bool,
}

impl SensorTest {
    fn apply(self, obs: &mut CreatureObservation) {
        if self.without_height {
            obs.tank_extras[19] = 0.;
        }
        if self.without_near_x {
            obs.tank_extras[20] = 0.;
        }
        if self.without_impact {
            obs.tank_extras[16..19].fill(0.);
        }
    }
}

#[derive(Clone, Copy)]
enum Fight {
    Hills(CpuPolicy, bool),
    Clock(ClockTankCoursePattern),
    ReversePatrol,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Win,
    Loss,
    Timeout,
    MutualDestruction,
    Uncredited,
}

#[derive(Debug, Default, PartialEq, Serialize)]
struct Actions {
    ready_ticks: u64,
    fire_ticks: u64,
    ready_fire_ticks: u64,
    drive_left_ticks: u64,
    drive_right_ticks: u64,
}

impl Actions {
    fn decide(
        &mut self,
        driver: &mut LiveCreatureDriver,
        obs: &CreatureObservation,
    ) -> TankControls {
        let c = driver.decide_tank(obs);
        let ready = obs.tank_extras[3] > 0.5;
        self.ready_ticks += u64::from(ready);
        self.fire_ticks += u64::from(c.fire);
        self.ready_fire_ticks += u64::from(ready && c.fire);
        self.drive_left_ticks += u64::from(c.drive_milli < -100);
        self.drive_right_ticks += u64::from(c.drive_milli > 100);
        c
    }
}

#[derive(Debug, PartialEq, Serialize)]
struct Battle {
    seed: u64,
    side: &'static str,
    opponent: &'static str,
    ticks: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_stop_tick: Option<u64>,
    outcome: Outcome,
    shots: u64,
    unauthorized_shots: u32,
    hits: u64,
    damage: f32,
    self_damage: f32,
    rolled_over: bool,
    actions: Actions,
    gunnery: Gunnery,
}

const SIDES: [&str; 2] = ["left", "right"];

fn hills(
    driver: &mut LiveCreatureDriver,
    seed: u64,
    seat: usize,
    policy: CpuPolicy,
    dodge: bool,
    opts: &Options,
) -> Result<Battle, String> {
    let mut config = ScorchedConfig {
        demo: true,
        cpu_policy: [policy; 2],
        cpu_dodging: [dodge; 2],
        ..ScorchedConfig::playable()
    };
    let enemy = 1 - seat;
    if opts.both_ready {
        config.first_to_fire = enemy;
    }
    let mut game = ScorchedState::new(config, seed);
    game.enable_pilots(ClockTankBrainMode::Mix);
    let sensor = PolarSensor::shared_for_body_length(TANK_BODY_LENGTH)?;
    let tanks = game.tank_states(game.world());
    let mut gunnery =
        Gunnery::start(tanks[seat].motion.position.y - tanks[enemy].motion.position.y);
    let mut history = TankHistory::default();
    let mut obs = CreatureObservation::default();
    let mut actions = Actions::default();
    let (mut hits, mut damage) = (0, 0.);
    let mut rolled_over = false;
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    while game.fighting() && game.tick < u64::from(opts.seconds) * u64::from(FIXED_HZ) {
        history.observe_duel(&game, seat, driver.last_tank_controls(), &sensor, &mut obs)?;
        opts.sensors.apply(&mut obs);
        let mut controls = [None; 2];
        controls[seat] = Some(actions.decide(driver, &obs));
        ScorchedScenario::step_with_pilots(&mut game, &[], dt, |_| controls);
        rolled_over |= game.tank_overturned(seat);
        gunnery.observe(&game, seat, 0, |_| false);
    }
    let gunnery = gunnery.finish(&game, seat, 0)?;
    for end in gunnery.rounds.iter().filter_map(|s| s.end) {
        hits += u64::from(end.damage > 0.);
        damage += end.damage;
    }
    let outcome = match game.winner() {
        Some(w) if w == seat => Outcome::Win,
        Some(_) => Outcome::Loss,
        None if game.fighting() => Outcome::Timeout,
        None => Outcome::MutualDestruction,
    };
    Ok(Battle {
        seed,
        side: SIDES[seat],
        opponent: config.cpu_label(enemy),
        ticks: game.tick,
        first_stop_tick: None,
        outcome,
        shots: game.tank_summary(seat).3,
        unauthorized_shots: 0,
        hits,
        damage,
        self_damage: gunnery.self_damage(),
        rolled_over,
        actions,
        gunnery,
    })
}

fn clock(
    driver: &mut LiveCreatureDriver,
    seed: u64,
    seat: usize,
    pattern: ClockTankCoursePattern,
    reverse_patrol: bool,
    sensors: SensorTest,
) -> Result<Battle, String> {
    let case = TankCase::seeded(seed, pattern, seat == 1);
    let (policy, dodge) = case.tier_cpu();
    let opponent = ScorchedConfig {
        cpu_policy: [policy; 2],
        cpu_dodging: [dodge; 2],
        ..Default::default()
    }
    .cpu_label(1 - seat);
    let opponent = match pattern {
        ClockTankCoursePattern::TankPatrol if reverse_patrol => "Reverse first",
        ClockTankCoursePattern::TankPatrol => "Forward first",
        ClockTankCoursePattern::TankCover if case.pines() => "Cover (pines)",
        ClockTankCoursePattern::TankCover => "Cover (digits)",
        p if !p.live_opponent() => p.label(),
        _ => opponent,
    };
    let mut episode = if reverse_patrol {
        TankEpisode::new_reverse_patrol(case, TankDriver::External)?
    } else {
        TankEpisode::new(case, TankDriver::External)?
    };
    let initial = episode.tick_sample().ok_or("No starting positions")?;
    let start = episode.duel().ok_or("No starting duel")?.tick;
    let mut gunnery = Gunnery::start(initial.position.y - initial.enemy_position.y);
    let sensor = episode.shared_sensor()?;
    let mut obs = CreatureObservation::default();
    let mut actions = Actions::default();
    loop {
        episode.observation_into(&sensor, &mut obs)?;
        sensors.apply(&mut obs);
        let progress = episode.step(actions.decide(driver, &obs));
        let duel = episode.duel().ok_or("Missing combat record")?;
        gunnery.observe(duel, seat, start, |id| episode.struck_digit(id));
        if let Some(end) = progress.outcome {
            let stats = episode.stats();
            let outcome = match end {
                ClockDuckOutcome::Exited => Outcome::Win,
                ClockDuckOutcome::Fell => Outcome::Loss,
                ClockDuckOutcome::TimedOut
                    if episode
                        .tick_sample()
                        .is_some_and(|s| !s.enemy_present || s.enemy_health <= 0.) =>
                {
                    Outcome::Uncredited
                }
                ClockDuckOutcome::TimedOut => Outcome::Timeout,
                ClockDuckOutcome::Dismissed => return Err("Clock dismissed the tank visit".into()),
            };
            let gunnery = gunnery.finish(duel, seat, start)?;
            return Ok(Battle {
                seed,
                side: SIDES[seat],
                opponent,
                ticks: progress.tick,
                first_stop_tick: episode.patrol_turn_tick(),
                outcome,
                shots: stats.shots,
                unauthorized_shots: stats.unauthorized_shots,
                hits: u64::from(stats.hits),
                damage: stats.damage_dealt,
                self_damage: gunnery.self_damage(),
                rolled_over: stats.rolled_over,
                actions,
                gunnery,
            });
        }
    }
}

#[derive(Debug, PartialEq, Serialize)]
struct Report {
    genome_id: String,
    generation: Option<u32>,
    arena: &'static str,
    seconds: u32,
    both_ready: bool,
    sensors: SensorTest,
    battles: Vec<Battle>,
}

/// Default 40 seeds for `tank-bench --range`: 10 short-range (`36–55 m`) and
/// 10 long-range (`56–80 m`) layouts spaced by stride 103 (coprime to both 21
/// and 25), each played once with immediate fire and once with
/// `TankCase::RANGE_CEASEFIRE_BIT` on identical battlefield geometry.
fn default_range_seeds() -> Vec<u64> {
    (0..20)
        .flat_map(|i| {
            let base = 42 + 103 * i;
            [base, base | TankCase::RANGE_CEASEFIRE_BIT]
        })
        .collect()
}

fn play(
    opts: &Options,
    pilot: &LiveCreatureDriver,
    generation: Option<u32>,
) -> Result<Report, String> {
    let mut seeds = opts.seeds.clone();
    if seeds.is_empty() {
        // The hill profile changes slowly with seed % 1000. Clock uses low
        // bits to choose the opponent and grain shape.
        seeds = if opts.range {
            default_range_seeds()
        } else if opts.clock || opts.patrol {
            (0..40).map(|i| 42 + 101 * i).collect()
        } else {
            (0..20).map(|i| 42 + 50 * i).collect()
        };
    }
    seeds.sort_unstable();
    if seeds.windows(2).any(|p| p[0] == p[1]) {
        return Err("Duplicate tank seeds would overweight a battlefield".into());
    }
    let fights: Vec<_> = if opts.patrol {
        vec![
            Fight::Clock(ClockTankCoursePattern::TankPatrol),
            Fight::ReversePatrol,
        ]
    } else if opts.range {
        vec![
            Fight::Clock(ClockTankCoursePattern::TankRange),
            Fight::Clock(ClockTankCoursePattern::TankHills),
            Fight::Clock(ClockTankCoursePattern::TankCover),
        ]
    } else if opts.clock {
        vec![
            Fight::Clock(ClockTankCoursePattern::TankDigits),
            Fight::Clock(ClockTankCoursePattern::TankDuel),
        ]
    } else {
        ScorchedConfig::CPU_CHOICES
            .map(|(p, d)| Fight::Hills(p, d))
            .to_vec()
    };
    let mut jobs = Vec::new();
    for seed in seeds {
        for &fight in &fights {
            for seat in 0..2 {
                jobs.push((seed, fight, seat));
            }
        }
    }
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads((opts.workers as usize).min(jobs.len()))
        .stack_size(8 * 1024 * 1024)
        .build()
        .map_err(|e| e.to_string())?;
    let battles = pool.install(|| {
        jobs.par_iter()
            .map(|&(seed, fight, seat)| {
                let mut driver = pilot.clone_fresh();
                let battle = match fight {
                    Fight::Hills(p, d) => hills(&mut driver, seed, seat, p, d, opts),
                    Fight::Clock(pattern) => {
                        clock(&mut driver, seed, seat, pattern, false, opts.sensors)
                    }
                    Fight::ReversePatrol => clock(
                        &mut driver,
                        seed,
                        seat,
                        ClockTankCoursePattern::TankPatrol,
                        true,
                        opts.sensors,
                    ),
                }?;
                if driver.invalid_decisions() != 0 {
                    return Err(format!(
                        "Invalid tank decision on seed {seed} from the {} against {}",
                        battle.side, battle.opponent
                    ));
                }
                Ok(battle)
            })
            .collect::<Result<Vec<_>, String>>()
    })?;
    Ok(Report {
        genome_id: pilot.genome_id().to_owned(),
        generation,
        sensors: opts.sensors,
        arena: if opts.patrol {
            "patrol"
        } else if opts.range {
            "range"
        } else if opts.clock {
            "clock"
        } else {
            "scorched-earth"
        },
        seconds: if opts.clock || opts.range || opts.patrol {
            VISIT_TICKS as u32 / FIXED_HZ
        } else {
            opts.seconds
        },
        both_ready: opts.both_ready,
        battles,
    })
}

fn table(report: &Report) -> String {
    let mut out = format!(
        "{} · {}s · {} · {}{}\n",
        report.arena,
        report.seconds,
        &report.genome_id[..12],
        report
            .generation
            .map_or_else(|| "unranked".into(), |g| format!("G{g}")),
        if report.both_ready {
            " · both ready"
        } else {
            ""
        }
    );
    if report.sensors.without_height {
        out.push_str("Fine goal height masked\n");
    }
    if report.sensors.without_near_x {
        out.push_str("Fine horizontal goal masked\n");
    }
    if report.sensors.without_impact {
        out.push_str("Own impact memory masked\n");
    }
    if report.arena == "patrol" {
        // Keep all four combinations separate. Aggregating either axis
        // alone makes a pilot driving only left look balanced.
        out.push_str("Order          Start  Visits  First stop  Round trip  Fired\n");
        let mut groups = BTreeMap::<_, Vec<&Battle>>::new();
        for b in &report.battles {
            groups.entry((b.opponent, b.side)).or_default().push(b);
        }
        for ((order, side), visits) in groups {
            writeln!(
                out,
                "{order:<14} {side:<5}  {:>6}  {:>10}  {:>10}  {:>5}",
                visits.len(),
                visits
                    .iter()
                    .filter(|v| v.first_stop_tick.is_some())
                    .count(),
                visits.iter().filter(|v| v.outcome == Outcome::Win).count(),
                visits.iter().filter(|v| v.unauthorized_shots > 0).count(),
            )
            .unwrap();
        }
        return out;
    }
    let mut groups = BTreeMap::<&str, Vec<&Battle>>::new();
    for b in &report.battles {
        for key in [b.opponent, b.side, b.gunnery.ground(), "total"] {
            groups.entry(key).or_default().push(b);
        }
    }
    out.push_str("Opponent / side     Win Loss Time Both  N/C  Shots NoFire Hits   HP out   HP self  Rolls    Fire%\n");
    for (key, battles) in &groups {
        let count = |res| battles.iter().filter(|b| b.outcome == res).count();
        let ready: u64 = battles.iter().map(|b| b.actions.ready_ticks).sum();
        let ready_fire: u64 = battles.iter().map(|b| b.actions.ready_fire_ticks).sum();
        let rate = if ready == 0 {
            "-".to_string()
        } else {
            format!("{:.2}", 100. * ready_fire as f64 / ready as f64)
        };
        writeln!(
            out,
            "{key:<19} {:>3} {:>4} {:>4} {:>4} {:>4} {:>6} {:>6} {:>4} {:>8.1} {:>9.1} {:>6} {:>8}",
            count(Outcome::Win),
            count(Outcome::Loss),
            count(Outcome::Timeout),
            count(Outcome::MutualDestruction),
            count(Outcome::Uncredited),
            battles.iter().map(|b| b.shots).sum::<u64>(),
            battles.iter().filter(|b| b.shots == 0).count(),
            battles.iter().map(|b| b.hits).sum::<u64>(),
            battles.iter().map(|b| b.damage).sum::<f32>(),
            battles.iter().map(|b| b.self_damage).sum::<f32>(),
            battles.iter().filter(|b| b.rolled_over).count(),
            rate
        )
        .unwrap();
    }
    out.push_str("Time = both alive at limit. Both = mutual destruction. N/C = Clock gave no kill credit.\nNoFire counts battles without a shot. Fire% shows trigger use while ready.\n");
    if report.arena == "range" {
        let early: Vec<_> = report
            .battles
            .iter()
            .filter(|b| b.unauthorized_shots > 0)
            .collect();
        writeln!(
            out,
            "{} shots broke the ceasefire across {} battles.",
            early.iter().map(|b| b.unauthorized_shots).sum::<u32>(),
            early.len(),
        )
        .unwrap();
    }
    let pairs = report.battles.chunks_exact(2);
    let n = pairs.len();
    let both = pairs
        .filter(|pair| pair.iter().all(|b| b.outcome == Outcome::Win))
        .count();
    writeln!(
        out,
        "Won from both seats on {both}/{n} pairs. Level starts differ by less than 0.5 m."
    )
    .unwrap();
    out.push_str("Launches              At 5°    Angle p10/50/90    Power % p10/50/90\n");
    for (key, battles) in groups {
        let rounds: Vec<_> = battles.iter().flat_map(|b| &b.gunnery.rounds).collect();
        if rounds.is_empty() {
            continue;
        }
        let floor = rounds
            .iter()
            .filter(|s| {
                (s.elevation_deg - engine_rapier::cannon::MIN_ELEVATION.to_degrees()).abs() < 0.0001
            })
            .count();
        writeln!(
            out,
            "{key:<19} {:>6.1}% {:>18} {:>19}",
            100. * floor as f32 / rounds.len() as f32,
            quantiles(rounds.iter().map(|s| s.elevation_deg)),
            quantiles(rounds.iter().map(|s| s.power_pct))
        )
        .unwrap();
    }
    let hurt = report
        .battles
        .iter()
        .filter(|b| {
            b.gunnery
                .rounds
                .iter()
                .any(|r| r.end.is_some_and(|e| e.self_damage > 0.))
        })
        .count();
    if hurt == 0 {
        out.push_str("No self-damaging impacts.\n");
        return out;
    }
    let replies: Vec<_> = report
        .battles
        .iter()
        .filter_map(|b| b.gunnery.after_self_hit.as_ref())
        .collect();
    let ended = replies.iter().filter(|r| r.hurt_again.is_some()).count();
    let repeat = replies
        .iter()
        .filter(|r| r.hurt_again == Some(true))
        .count();
    let hits = replies.iter().filter(|r| r.hit_enemy == Some(true)).count();
    writeln!(
        out,
        "After a first self-hit, {}/{hurt} fired again. Of {ended} resolved follow-ups, {repeat} hurt self and {hits} hit the enemy.",
        replies.len(),
    )
    .unwrap();
    if !replies.is_empty() {
        writeln!(
            out,
            "Follow-up changes (p10/50/90)   Angle {}°   Power {} m/s",
            quantiles(replies.iter().map(|r| r.elevation_change_deg)),
            quantiles(replies.iter().map(|r| r.power_change_mps))
        )
        .unwrap();
    }
    out
}

fn quantiles(values: impl Iterator<Item = f32>) -> String {
    let mut v: Vec<_> = values.collect();
    v.sort_by(f32::total_cmp);
    [10, 50, 90]
        .map(|p| format!("{:.1}", v[((v.len() - 1) * p + 50) / 100]))
        .join("/")
}

pub(super) fn run(opts: Options) -> Result<(), Box<dyn std::error::Error>> {
    let entry = if let Some(host) = &opts.remote {
        remote_champion(host.clone(), &opts.brain, "Tank benchmark", None)?
    } else {
        load_spec(&resolve_brain_library(opts.library.clone())?, &opts.brain)?
    };
    if entry.origin.task != CreatureTask::ClockTank {
        return Err("Choose a Clock tank brain".into());
    }
    let pilot = LiveCreatureDriver::from_entry(&entry, BodyProfile::tank())?;
    let report = play(&opts, &pilot, entry.origin.generation)?;
    if let Some(path) = &opts.json_out {
        serde_json::to_writer_pretty(File::create_new(path)?, &report)?;
    }
    match opts.format {
        OutputFormat::Table => print!("{}", table(&report)),
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use engine_common::brain_controls::BrainBinding;
    use spacewars_ai::c3::C3Genome;
    use std::sync::Arc;

    fn opts(extra: &[&str]) -> Options {
        let args = crate::Args::try_parse_from(
            [
                "engine-agent",
                "tank-bench",
                "--brain",
                "test",
                "--seeds",
                "42",
            ]
            .into_iter()
            .chain(extra.iter().copied()),
        )
        .unwrap();
        let Some(super::super::Command::TankBench(options)) = args.command else {
            panic!()
        };
        options
    }

    fn pilot() -> LiveCreatureDriver {
        LiveCreatureDriver::from_genome(
            "test",
            "Test",
            Arc::new(C3Genome::random_for_binding(41, 0, BrainBinding::tank())),
            BodyProfile::tank(),
        )
        .unwrap()
    }

    #[test]
    fn each_seed_plays_all_six_opponents_from_fresh_seats_in_worker_independent_order() {
        let pilot = pilot();
        let mut args = opts(&["--seconds", "1", "--workers", "1"]);
        let report = play(&args, &pilot, None).unwrap();
        assert_eq!(report.battles.len(), 12);
        let mut seen = std::collections::BTreeSet::new();
        for pair in report.battles.chunks_exact(2) {
            assert_eq!([pair[0].side, pair[1].side], SIDES);
            assert_eq!(pair[0].opponent, pair[1].opponent);
            assert!(seen.insert(pair[0].opponent));
            for b in pair {
                assert_eq!((b.seed, b.ticks, b.outcome), (42, 60, Outcome::Timeout));
                assert_eq!(b.actions.ready_fire_ticks, b.shots);
            }
        }
        assert!(table(&report).contains("Plotting + dodge"));
        args.workers = 2;
        assert_eq!(report, play(&args, &pilot, None).unwrap());
        args.seeds.push(42);
        assert!(play(&args, &pilot, None).unwrap_err().contains("Duplicate"));
    }

    #[test]
    fn clock_uses_both_combat_patterns_and_their_actual_time_limit() {
        let mut args = opts(&["--clock"]);
        args.seeds.push(44);
        let report = play(&args, &pilot(), Some(5)).unwrap();
        assert_eq!(report.seconds, 25);
        assert_eq!(report.battles.len(), 8);
        for pair in report.battles.chunks_exact(2) {
            assert_eq!([pair[0].side, pair[1].side], SIDES);
            assert_eq!(pair[0].opponent, pair[1].opponent);
            assert!(pair.iter().all(|b| b.ticks > 0 && b.ticks <= 1500));
        }
        let names: std::collections::BTreeSet<_> =
            report.battles.iter().map(|b| b.opponent).collect();
        assert_eq!(names.len(), 4);
    }

    #[test]
    fn range_pairs_stationary_targets_with_both_kinds_of_cover() {
        let mut args = opts(&["--range", "--without-impact"]);
        args.seeds.push(42 + 1024);
        args.seeds.push(42 + 2048);
        let report = play(&args, &pilot(), None).unwrap();
        assert_eq!(report.battles.len(), 18);
        assert!(report.sensors.without_impact);
        assert!(table(&report).contains("Cover (pines)"));
        assert!(table(&report).contains("Cover (digits)"));
        assert!(table(&report).contains("ceasefire"));
        assert!(report.battles.iter().all(|b| {
            b.unauthorized_shots == 0
                || b.opponent.starts_with("Cover")
                || (b.opponent == "Range" && b.seed & TankCase::RANGE_CEASEFIRE_BIT != 0)
        }));
        for pair in report.battles.chunks_exact(2) {
            assert_eq!(
                pair[0].gunnery.start_height_m,
                -pair[1].gunnery.start_height_m
            );
            assert!(
                pair.iter()
                    .all(|b| b.shots == b.gunnery.rounds.len() as u64)
            );
        }
        // Verify the 40 default `--range` seeds form 10 short-range and 10
        // long-range matched pairs (identical geometry under immediate and
        // delayed fire) spanning the full short and long distance bands.
        let default_seeds = default_range_seeds();
        assert_eq!(default_seeds.len(), 40);
        let mut sorted = default_seeds.clone();
        sorted.sort_unstable();
        assert!(sorted.windows(2).all(|w| w[0] != w[1]));
        let mut default_cells = [0usize; 4];
        let mut short_widths = Vec::new();
        let mut long_widths = Vec::new();
        for pair in default_seeds.chunks_exact(2) {
            let imm = TankCase::seeded(pair[0], ClockTankCoursePattern::TankRange, false);
            let del = TankCase::seeded(pair[1], ClockTankCoursePattern::TankRange, false);
            assert!(!imm.range_delayed_fire());
            assert!(del.range_delayed_fire());
            assert_eq!(imm.second_variant(), del.second_variant());
            assert_eq!(imm.range_width(), del.range_width());
            assert_eq!(imm.range_wall(), del.range_wall());
            let w = imm.range_width().unwrap();
            if imm.second_variant() {
                long_widths.push(w);
            } else {
                short_widths.push(w);
            }
            for case in [imm, del] {
                let idx = usize::from(case.second_variant())
                    | (usize::from(case.range_delayed_fire()) << 1);
                default_cells[idx] += 1;
            }
        }
        assert_eq!(default_cells, [10, 10, 10, 10]);
        assert!(short_widths.iter().copied().fold(f32::INFINITY, f32::min) <= 38.0);
        assert!(short_widths.iter().copied().fold(0.0, f32::max) >= 54.0);
        assert!(long_widths.iter().copied().fold(f32::INFINITY, f32::min) <= 58.0);
        assert!(long_widths.iter().copied().fold(0.0, f32::max) >= 78.0);
    }

    #[test]
    fn patrol_checks_both_orders_in_both_seats() {
        let mut args = opts(&["--patrol", "--workers", "1"]);
        args.seeds.push(1067);
        let pilot = pilot();
        let report = play(&args, &pilot, None).unwrap();
        assert_eq!(report.arena, "patrol");
        assert_eq!(report.seconds, 25);
        assert_eq!(report.battles.len(), 8);
        for layout in report.battles.chunks_exact(4) {
            for (i, b) in layout.iter().enumerate() {
                assert_eq!(b.seed, layout[0].seed);
                assert_eq!(b.side, SIDES[i % 2]);
                assert_eq!(b.opponent, ["Forward first", "Reverse first"][i / 2]);
                assert_eq!(b.shots, u64::from(b.unauthorized_shots));
                if b.outcome == Outcome::Win {
                    assert!(b.first_stop_tick.is_some_and(|tick| tick < b.ticks));
                    assert_eq!(b.shots, 0);
                }
            }
        }
        assert_eq!(table(&report).matches("Reverse first").count(), 2);
        args.workers = 2;
        assert_eq!(report, play(&args, &pilot, None).unwrap());
    }

    #[test]
    fn weapon_history_and_goal_channels_are_independently_removable() {
        for (flag, height, horizontal, impact) in [
            ("--without-height", 0., 1., 1.),
            ("--without-near-x", 1., 0., 1.),
            ("--without-impact", 1., 1., 0.),
        ] {
            let mut obs = CreatureObservation::default();
            obs.tank_extras.fill(1.);
            opts(&[flag]).sensors.apply(&mut obs);
            assert_eq!(obs.tank_extras[..16], [1.; 16]);
            assert_eq!(obs.tank_extras[16..19], [impact; 3]);
            assert_eq!(obs.tank_extras[19], height);
            assert_eq!(obs.tank_extras[20], horizontal);
        }
    }

    #[test]
    fn incompatible_battle_options_fail_before_contacting_a_trainer() {
        for extra in [
            &["--seconds", "0"][..],
            &["--workers", "0"],
            &["--clock", "--seconds", "1"],
            &["--remote", "test", "--library", "tmp"],
            &["--clock", "--both-ready"],
            &["--clock", "--range"],
            &["--range", "--seconds", "10"],
            &["--patrol", "--clock"],
            &["--patrol", "--range"],
            &["--patrol", "--both-ready"],
            &["--patrol", "--seconds", "10"],
        ] {
            assert!(
                crate::Args::try_parse_from(
                    ["engine-agent", "tank-bench", "--brain", "test"]
                        .into_iter()
                        .chain(extra.iter().copied())
                )
                .is_err()
            );
        }
    }
}
