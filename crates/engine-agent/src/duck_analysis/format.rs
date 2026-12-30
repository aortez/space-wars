//! Readable Markdown/terminal report formatting for [`AnalysisReport`].

use super::{
    AnalysisReport, BehaviorProfile, LayerMetrics, LesionReportRow, MemoryUnitDynamics,
    RunAnalysis, ScalarSpread, SensoryPathway, SensoryProfile,
};
use engine_common::CreatureTask;
use std::fmt::Write;

/// Renders a complete analysis report as readable Markdown tables.
pub fn render_markdown(report: &AnalysisReport) -> String {
    let mut out = String::new();
    let task = report
        .suite_patterns
        .first()
        .map_or(CreatureTask::ClockDuck, |p| p.task());
    let patterns: Vec<&str> = report.suite_patterns.iter().map(|p| p.slug()).collect();
    let _ = writeln!(out, "# {} Behavior & Brain Analysis", task.label());
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "- Suite: `{}` ({} mirrored pairs / {} visits per policy, seed `{}`)",
        patterns.join(", "),
        report.total_pairs,
        report.total_pairs * 2,
        report.seed
    );
    let _ = writeln!(
        out,
        "- Contract: `{}` / `{}` (cadence: {} tick{})",
        report.recipe,
        report.scoring,
        report.decision_ticks,
        if report.decision_ticks == 1 { "" } else { "s" }
    );
    let _ = writeln!(
        out,
        "- Shared probe observations: `{}` (`{}` neural, `{}` scripted; scripted probes carry neutral `prev_ctrl`) | Untrained C3 baselines: `{}`",
        report.probe_observations,
        report.probe_neural_observations,
        report.probe_scripted_observations,
        report.untrained_count
    );
    let _ = writeln!(out);

    // 1. Top-level trained vs untrained vs reference comparison table.
    let _ = writeln!(
        out,
        "## 1. Policy Overview (Trained vs. Untrained & References)"
    );
    let _ = writeln!(out);
    write_behavior_header(&mut out, task);
    let scripted_label = match task {
        CreatureTask::ClockDuck => "Scripted duck",
        CreatureTask::ClockCrow => "Scripted crow",
        CreatureTask::ClockTank => "Scripted tank",
        CreatureTask::Spaceling => "Scripted spaceling",
        CreatureTask::SpacewarsShip => "Scripted ship",
        CreatureTask::NesFalling => "Scripted Falling",
        CreatureTask::NesSmb => "Scripted SMB",
        CreatureTask::NesSmbGym => "Scripted SMB Gym",
        CreatureTask::NesContra => "Scripted Contra",
        CreatureTask::NesSmb2 => "Scripted SMB2",
        CreatureTask::NesBubbleBobble => "Scripted Bubble Bobble",
        CreatureTask::NesSmb3 => "Scripted SMB3",
        CreatureTask::NesLifeForce => "Scripted Life Force",
    };
    write_behavior_row(&mut out, scripted_label, &report.scripted);
    write_behavior_row(&mut out, "Random controls", &report.random);
    write_behavior_row(
        &mut out,
        &format!("Untrained C3 (n={})", report.untrained_count),
        &report.untrained,
    );
    for run in &report.runs {
        if let Some(champ) = &run.champion {
            let gen_tag = run
                .champion_generation
                .map_or_else(|| "?".into(), |g| format!("gen {g}"));
            let name = if report.runs.len() == 1 {
                format!("Champion ({gen_tag})")
            } else {
                format!("{} champ ({gen_tag})", run.label)
            };
            write_behavior_row(&mut out, &name, champ);
        }
    }
    let _ = writeln!(out);
    let untrained_exiting = report
        .untrained_exit_rates
        .iter()
        .filter(|&&r| r > 0.0)
        .count();
    let _ = writeln!(
        out,
        "Untrained C3 exit rates: {untrained_exiting}/{} exited at least once (per-genome: {}).",
        report.untrained_count,
        report
            .untrained_exit_rates
            .iter()
            .map(|r| pct(*r))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if !report.untrained.failure_leg_counts.is_empty() {
        let _ = writeln!(
            out,
            "Untrained non-exit termination legs: {}.",
            fmt_legs(&report.untrained)
        );
    }
    let _ = writeln!(out);

    // 2. Per-run deep dives.
    for (idx, run) in report.runs.iter().enumerate() {
        write_run_section(&mut out, report, run, idx + 1);
    }

    // 3. Cross-run comparison when analyzing multiple runs.
    if report.runs.len() >= 2 {
        let _ = writeln!(out, "## Cross-Run Population Comparison");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Run | Gen | Active Mix | Champ Exit | Pop Med Exit | Pop Q3 Exit | Champ Run% | Champ JumpHz | Within Pop Action Δ |"
        );
        let _ = writeln!(out, "|---|---:|---|---:|---:|---:|---:|---:|---:|");
        for run in &report.runs {
            let mix = run
                .active_patterns
                .iter()
                .map(|p| p.slug())
                .collect::<Vec<_>>()
                .join(",");
            let champ_exit = run
                .champion
                .as_ref()
                .map_or("—".into(), |c| pct(c.exit_rate));
            let champ_run = run
                .champion
                .as_ref()
                .and_then(|c| c.controls.as_ref())
                .map_or("—".into(), |c| pct(c.run_fraction));
            let champ_jmp = run
                .champion
                .as_ref()
                .and_then(|c| c.controls.as_ref())
                .map_or("—".into(), |c| format!("{:.2}", c.jump_press_hz));
            let within_act = run.diversity.as_ref().map_or("—".into(), |d| {
                format!("{:.3}", d.action_disagreement.mean)
            });
            let _ = writeln!(
                out,
                "| {} | {} | `{}` | {} | {} | {} | {} | {} | {} |",
                run.label,
                run.completed,
                mix,
                champ_exit,
                pct(run.population_spread.exit_rate.median),
                pct(run.population_spread.exit_rate.q3),
                champ_run,
                champ_jmp,
                within_act
            );
        }
        let _ = writeln!(out);

        if !report.comparisons.is_empty() {
            let _ = writeln!(
                out,
                "| Pair | Champ Weight RMS | Champ Action Δ (M/J/R/D) | Between-Pop Weight RMS | Between-Pop Action Δ |"
            );
            let _ = writeln!(out, "|---|---:|---|---:|---:|");
            for cmp in &report.comparisons {
                let cw = cmp
                    .champion_weight_distance
                    .map_or("—".into(), |v| format!("{v:.4}"));
                let ca = match (
                    cmp.champion_action_disagreement,
                    cmp.champion_action_disagreement_per_head.as_deref(),
                ) {
                    (Some(m), Some(h)) => {
                        let parts: Vec<String> = h.iter().map(|v| format!("{v:.2}")).collect();
                        format!("{m:.3} ({})", parts.join("/"))
                    }
                    _ => "—".into(),
                };
                let bw = cmp
                    .between_population_weight_distance
                    .map_or("—".into(), |v| format!("{v:.4}"));
                let ba = cmp
                    .between_population_action_disagreement
                    .map_or("—".into(), |v| format!("{v:.3}"));
                let _ = writeln!(
                    out,
                    "| {} vs {} | {} | {} | {} | {} |",
                    cmp.a_label, cmp.b_label, cw, ca, bw, ba
                );
            }
            let _ = writeln!(out);
        }
    }

    out
}

fn write_run_section(out: &mut String, report: &AnalysisReport, run: &RunAnalysis, number: usize) {
    let heading = if report.runs.len() == 1 {
        format!("## 2. Run Deep Dive: `{}`", run.label)
    } else {
        format!("## Run {number}: `{}`", run.label)
    };
    let _ = writeln!(out, "{heading}");
    let _ = writeln!(out);
    let active_mix = run
        .active_patterns
        .iter()
        .map(|p| p.slug())
        .collect::<Vec<_>>()
        .join(", ");
    let tier_str = run
        .curriculum_tier
        .map_or_else(|| "none".into(), |t| format!("Tier {t}"));
    let _ = writeln!(
        out,
        "- Directory: `{}` | Completed gen: `{}` | Phase: `{:?}` | Active mix: `{}` (auto-curriculum: `{}`, {})",
        run.directory, run.completed, run.phase, active_mix, run.auto_curriculum, tier_str
    );
    if let (Some(g), Some(id)) = (run.champion_generation, &run.champion_genome_id) {
        let _ = writeln!(out, "- Latest champion: gen `{g}`, genome `{id}`");
    }
    if !run.graduations.is_empty() {
        let grads = run
            .graduations
            .iter()
            .map(|(generation, from, to)| format!("gen {generation} (T{from}->T{to})"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "- Curriculum graduations: {grads}");
    }
    if let Some(champ) = &run.champion
        && !champ.failure_leg_counts.is_empty()
    {
        let _ = writeln!(
            out,
            "- Champion non-exit termination legs: {}",
            fmt_legs(champ)
        );
    }
    if let Some(mt) = &run.mutation_telemetry {
        let _ = writeln!(
            out,
            "- Islands & mutation: `{}` islands | migrations: `{}` | champion pins: `{}` | children beat parent: `{}` | survived: `{}`",
            mt.islands,
            mt.migrations,
            mt.champion_pins,
            pct(mt.beat_parent_rate),
            pct(mt.survived_rate),
        );
    }
    let _ = writeln!(out);

    if let Some(mt) = &run.mutation_telemetry
        && !mt.arms.is_empty()
        && mt.total_children > 0
    {
        let _ = writeln!(out, "### Mutation Portfolio Effectiveness");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Arm | Children | Beat Parent% | Survived% | Promotions | Latest Share |"
        );
        let _ = writeln!(out, "|---|---:|---:|---:|---:|---:|");
        for arm in &mt.arms {
            let _ = writeln!(
                out,
                "| `{}` | {} | {} | {} | {} | {} |",
                arm.arm,
                arm.children,
                pct(arm.beat_parent_rate),
                pct(arm.survived_rate),
                arm.promotions,
                pct(arm.latest_share),
            );
        }
        let _ = writeln!(out);
    }

    // 2D Generalization Ladder.
    if !run.tier_ladder.is_empty() {
        let _ = writeln!(out, "### Curriculum Tier Generalization Ladder");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Tier | Pattern | Champ Exit% | Both Doors% | Fall% | Med Exit | Untrained% | Scripted% |"
        );
        let _ = writeln!(out, "|---:|---|---:|---:|---:|---:|---:|---:|");
        for row in &run.tier_ladder {
            let tier = row
                .pattern
                .curriculum_tier()
                .map_or_else(|| "—".into(), |t| format!("T{t}"));
            let _ = writeln!(
                out,
                "| {} | `{}` | {} | {} | {} | {} | {} | {} |",
                tier,
                row.pattern.slug(),
                pct(row.champion_exit_rate),
                pct(row.champion_both_doors_rate),
                pct(row.champion_fall_rate),
                opt_sec(row.champion_median_exit_seconds),
                pct(row.untrained_exit_rate),
                pct(row.scripted_exit_rate),
            );
        }
        let _ = writeln!(out);
    }

    // Held-out zero-shot transfer to unseen unmodified World 1 (`1-1`..`1-4`) for SMB Gym runs.
    if !run.real_smb_transfer.is_empty() {
        let sample_note = run
            .real_smb_transfer_pairs
            .map_or_else(String::new, |pairs| {
                let pair_word = if pairs == 1 { "pair" } else { "pairs" };
                format!(
                    "; {pairs} {pair_word} / {} start delays per stage",
                    pairs * 2
                )
            });
        let _ = writeln!(
            out,
            "### Held-Out Real SMB1 Transfer (Unseen World 1: 1-1..1-4{sample_note})"
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Stage | Pattern | Champ Clear% | Both Phases% | Death% | Med Clear | Untrained% | Scripted% |"
        );
        let _ = writeln!(out, "|---:|---|---:|---:|---:|---:|---:|---:|");
        for row in &run.real_smb_transfer {
            let tier = row
                .pattern
                .curriculum_tier()
                .map_or_else(|| "—".into(), |t| format!("T{t}"));
            let _ = writeln!(
                out,
                "| {} | `{}` | {} | {} | {} | {} | {} | {} |",
                tier,
                row.pattern.slug(),
                pct(row.champion_exit_rate),
                pct(row.champion_both_doors_rate),
                pct(row.champion_fall_rate),
                opt_sec(row.champion_median_exit_seconds),
                pct(row.untrained_exit_rate),
                pct(row.scripted_exit_rate),
            );
        }
        let _ = writeln!(out);
    }

    // Developmental Arc (Archived Champions).
    if !run.archive_arc.is_empty() {
        let _ = writeln!(out, "### Champion Developmental Arc (Held-Out Suite)");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Gen | Genome | Exit% | L/R% | Both% | Fall% | Med s | GoalPush | Run% | Jump% | JmpHz (Grnd%) | Part% | Bonk% | Dive% | Air% |"
        );
        let _ = writeln!(
            out,
            "|---:|---|---:|---|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|"
        );
        for pt in &run.archive_arc {
            let b = &pt.behavior;
            let (gp, run_f, jmp_f, jmp_hz, dive_f) = ctrl_cols(b);
            let (part_f, bonk_f, _) = jump_precision_cols(b);
            let _ = writeln!(
                out,
                "| {} | `{}` | {} | {}/{} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                pt.generation,
                short_id(&pt.genome_id),
                pct(b.exit_rate),
                pct(b.left_door_exit_rate),
                pct(b.right_door_exit_rate),
                pct(b.both_doors_rate),
                pct(b.fall_rate),
                opt_sec(b.median_exit_seconds),
                gp,
                run_f,
                jmp_f,
                jmp_hz,
                part_f,
                bonk_f,
                dive_f,
                pct(b.airborne_fraction),
            );
        }
        let _ = writeln!(out);
    }

    // Breeding Population Spread.
    let task = report
        .suite_patterns
        .first()
        .map_or(CreatureTask::ClockDuck, |p| p.task());
    let ps = &run.population_spread;
    let _ = writeln!(
        out,
        "### Breeding Population Spread ({}/{} evaluated; {} {}, {} {})",
        ps.evaluated_count,
        ps.total_population,
        ps.exiting_members,
        if task == CreatureTask::NesLifeForce {
            "clearing"
        } else {
            "exiting"
        },
        ps.both_doors_members,
        if task == CreatureTask::NesLifeForce {
            "both-phases"
        } else {
            "both-doors"
        }
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "| Metric | Min | Q1 | Median | Q3 | Max | Mean |");
    let _ = writeln!(out, "|---|---:|---:|---:|---:|---:|---:|");
    if task == CreatureTask::NesLifeForce {
        write_spread_pct(out, "Clear rate", &ps.exit_rate);
        write_spread_pct(out, "Both-phases rate", &ps.both_doors_rate);
        write_spread_pct(out, "Death rate", &ps.fall_rate);
        write_spread_num(out, "Mean zones", &ps.mean_crossings, 2);
        write_spread_pct(out, "Goal-aligned push", &ps.goal_push_fraction);
        write_spread_pct(out, "Power/A held", &ps.run_fraction);
        write_spread_pct(out, "Fire/B held", &ps.jump_fraction);
        write_spread_num(out, "Fire/B presses / sec", &ps.jump_press_hz, 2);
        write_spread_pct(out, "Move Y Down held", &ps.dive_fraction);
        write_spread_pct(out, "Armed time", &ps.ledge_fraction);
    } else {
        write_spread_pct(out, "Exit rate", &ps.exit_rate);
        write_spread_pct(out, "Both-doors rate", &ps.both_doors_rate);
        write_spread_pct(out, "Fall rate", &ps.fall_rate);
        write_spread_num(out, "Mean crossings/legs", &ps.mean_crossings, 2);
        write_spread_pct(out, "Goal-aligned push", &ps.goal_push_fraction);
        write_spread_pct(out, "Run held", &ps.run_fraction);
        write_spread_pct(out, "Jump held", &ps.jump_fraction);
        write_spread_num(out, "Jump presses / sec", &ps.jump_press_hz, 2);
        write_spread_pct(out, "Grounded jump share", &ps.grounded_jump_fraction);
        if matches!(task, CreatureTask::NesSmb | CreatureTask::NesSmbGym) {
            write_spread_num(out, "Jumps / visit", &ps.jumps_per_visit, 2);
            write_spread_num(out, "Jumps / clear", &ps.jumps_per_clear, 2);
            write_spread_pct(out, "Left move share", &ps.left_move_fraction);
        }
        write_spread_pct(out, "Partial jump share", &ps.partial_jump_fraction);
        write_spread_pct(out, "Ceiling bonk share", &ps.ceiling_bonk_fraction);
        write_spread_pct(out, "Dive held", &ps.dive_fraction);
        write_spread_pct(out, "Airborne time", &ps.airborne_fraction);
        write_spread_pct(out, "Ledge hang time", &ps.ledge_fraction);
        write_spread_num(out, "Wall jumps / visit", &ps.wall_jumps_per_visit, 2);
        write_spread_pct(out, "Wall slide time", &ps.wall_slide_fraction);
    }
    let _ = writeln!(out);

    // Diversity & Archetypes.
    if let Some(div) = &run.diversity {
        let _ = writeln!(
            out,
            "### Population Diversity ({} pairwise comparisons on {} shared probes)",
            div.pairs_compared, report.probe_observations
        );
        let _ = writeln!(out);
        let corr = div
            .geno_pheno_correlation
            .map_or_else(|| "n/a".into(), |r| format!("{r:+.3}"));
        let h = &div.action_disagreement_per_head;
        let head_labels: &[&str] = if h.len() == 6 {
            &["Trn", "Thr", "Brk", "Wng", "Can", "Las"]
        } else if task == CreatureTask::NesLifeForce {
            &["Mx", "My", "Fir", "Pwr"]
        } else {
            &["M", "J", "R", "D"]
        };
        let heads_fmt: Vec<String> = h
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let lbl = head_labels.get(i).copied().unwrap_or("A");
                format!("{lbl} `{v:.3}`")
            })
            .collect();
        let _ = writeln!(
            out,
            "- Genotypic weight RMS: min `{:.4}` | med `{:.4}` | mean `{:.4}` | max `{:.4}`",
            div.weight_distance.min,
            div.weight_distance.median,
            div.weight_distance.mean,
            div.weight_distance.max
        );
        let _ = writeln!(
            out,
            "- Phenotypic action Δ: min `{:.3}` | med `{:.3}` | mean `{:.3}` | max `{:.3}` (heads {})",
            div.action_disagreement.min,
            div.action_disagreement.median,
            div.action_disagreement.mean,
            div.action_disagreement.max,
            heads_fmt.join(", ")
        );
        let _ = writeln!(
            out,
            "- Genotype–phenotype correlation (Pearson r): `{corr}`"
        );
        let _ = writeln!(out);
    }

    if let Some(arch) = &run.archetypes {
        let _ = writeln!(
            out,
            "### Behavioral Archetypes (pool: {}, n={})",
            arch.pool_label, arch.pool_size
        );
        let _ = writeln!(out);
        if task == CreatureTask::NesLifeForce {
            let _ = writeln!(
                out,
                "| Role | Rank | Genome | Clear% | P0/P1% | Death% | Med s | GoalPush | Power% | Fire% | FirHz | Down% | Armed% |"
            );
            let _ = writeln!(
                out,
                "|---|---:|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|"
            );
            for e in &arch.entries {
                let b = &e.behavior;
                let (gp, run_f, jmp_f, _, dive_f) = ctrl_cols(b);
                let fir_hz = b
                    .controls
                    .as_ref()
                    .map_or_else(|| "—".into(), |c| format!("{:.2}", c.jump_press_hz));
                let _ = writeln!(
                    out,
                    "| `{}` | #{} | `{}` | {} | {}/{} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    e.role,
                    e.rank,
                    short_id(&e.genome_id),
                    pct(b.exit_rate),
                    pct(b.left_door_exit_rate),
                    pct(b.right_door_exit_rate),
                    pct(b.fall_rate),
                    opt_sec(b.median_exit_seconds),
                    gp,
                    run_f,
                    jmp_f,
                    fir_hz,
                    dive_f,
                    pct(b.ledge_fraction),
                );
            }
        } else {
            let _ = writeln!(
                out,
                "| Role | Rank | Genome | Exit% | L/R% | Fall% | Med s | GoalPush | Run% | Jump% | JmpHz (Grnd%) | Part% | Bonk% | Dive% | Ledge% |"
            );
            let _ = writeln!(
                out,
                "|---|---:|---|---:|---|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|"
            );
            for e in &arch.entries {
                let b = &e.behavior;
                let (gp, run_f, jmp_f, jmp_hz, dive_f) = ctrl_cols(b);
                let (part_f, bonk_f, _) = jump_precision_cols(b);
                let _ = writeln!(
                    out,
                    "| `{}` | #{} | `{}` | {} | {}/{} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    e.role,
                    e.rank,
                    short_id(&e.genome_id),
                    pct(b.exit_rate),
                    pct(b.left_door_exit_rate),
                    pct(b.right_door_exit_rate),
                    pct(b.fall_rate),
                    opt_sec(b.median_exit_seconds),
                    gp,
                    run_f,
                    jmp_f,
                    jmp_hz,
                    part_f,
                    bonk_f,
                    dive_f,
                    pct(b.ledge_fraction),
                );
            }
        }
        if let Some(pair) = &arch.most_distinct_pair {
            let h = &pair.action_disagreement_per_head;
            let head_labels: &[&str] = if h.len() == 6 {
                &["Trn", "Thr", "Brk", "Wng", "Can", "Las"]
            } else if task == CreatureTask::NesLifeForce {
                &["Mx", "My", "Fir", "Pwr"]
            } else {
                &["M", "J", "R", "D"]
            };
            let heads_fmt: Vec<String> = h
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let lbl = head_labels.get(i).copied().unwrap_or("A");
                    format!("{lbl} `{v:.2}`")
                })
                .collect();
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "Most phenotypically distinct pair in pool: rank `#{} ({})` ({}) vs rank `#{} ({})` ({}) — weight RMS `{:.4}`, action Δ `{:.3}` ({}).",
                pair.a_rank,
                short_id(&pair.a_genome_id),
                pct(pair.a_exit_rate),
                pair.b_rank,
                short_id(&pair.b_genome_id),
                pct(pair.b_exit_rate),
                pair.weight_distance,
                pair.action_disagreement,
                heads_fmt.join(", ")
            );
        }
        let _ = writeln!(out);
    }

    // Brain Internals: Sensory Pathway Sensitivity.
    if let Some(champ_s) = &run.champion_sensory {
        let task = report
            .suite_patterns
            .first()
            .map_or(CreatureTask::ClockDuck, |p| p.task());
        write_sensory_table(
            out,
            task,
            &report.untrained_sensory,
            champ_s,
            run.population_mean_sensory.as_ref(),
        );
    }

    // Brain Internals: Closed-Loop Champion Lesion Knockouts.
    if !run.lesions.is_empty()
        && let Some(baseline) = &run.champion
    {
        write_lesion_table(out, baseline, &run.lesions);
    }

    // Brain Internals: Leaky-recurrent Memory Unit Dynamics.
    if !run.memory_units.is_empty() {
        write_memory_dynamics_table(out, &run.memory_units);
    }

    // Brain Internals: Per-Layer Weight RMS & Drift.
    if !run.layers.is_empty() {
        write_layer_table(out, &run.layers);
    }
}

fn write_behavior_header(out: &mut String, task: CreatureTask) {
    if task == CreatureTask::NesLifeForce {
        let _ = writeln!(
            out,
            "| Policy | Clear% | P0/P1% | Both% | Death% | Med s | GoalPush | Vel->Goal | Abs MoveX | P0/P1 MoveX | Flip/s | Power% | Fire% | FirHz (Grnd%) | Part% | Bonk% | Rise (bl p10/50/90) | Down% | Air% | Armed% |"
        );
    } else {
        let _ = writeln!(
            out,
            "| Policy | Exit% | L/R% | Both% | Fall% | Med s | GoalPush | Vel->Goal | Abs Move | L/R Move | Flip/s | Run% | Jump% | JmpHz (Grnd%) | Part% | Bonk% | Rise (bl p10/50/90) | Dive% | Air% | Ledge% |"
        );
    }
    let _ = writeln!(
        out,
        "|---|---:|---|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---|---:|---:|---|---:|---:|---:|"
    );
}

fn write_behavior_row(out: &mut String, label: &str, b: &BehaviorProfile) {
    let (gp, run_f, jmp_f, jmp_hz, dive_f) = ctrl_cols(b);
    let (part_f, bonk_f, rise_bl) = jump_precision_cols(b);
    let (abs_mv, lr_mv, flip_hz) = match &b.controls {
        Some(c) => (
            format!("{:.2}", c.mean_abs_move),
            format!(
                "{:+.2}/{:+.2}",
                c.left_door_signed_move, c.right_door_signed_move
            ),
            format!("{:.2}", c.direction_flip_hz),
        ),
        None => ("—".into(), "—".into(), "—".into()),
    };
    let _ = writeln!(
        out,
        "| {} | {} | {}/{} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
        label,
        pct(b.exit_rate),
        pct(b.left_door_exit_rate),
        pct(b.right_door_exit_rate),
        pct(b.both_doors_rate),
        pct(b.fall_rate),
        opt_sec(b.median_exit_seconds),
        gp,
        pct(b.vel_goal_aligned_fraction),
        abs_mv,
        lr_mv,
        flip_hz,
        run_f,
        jmp_f,
        jmp_hz,
        part_f,
        bonk_f,
        rise_bl,
        dive_f,
        pct(b.airborne_fraction),
        pct(b.ledge_fraction),
    );
}

fn sensory_head_labels(task: CreatureTask) -> [&'static str; 4] {
    match task {
        CreatureTask::ClockCrow => ["Move X", "Flap Y", "Flap", "Peck"],
        CreatureTask::ClockTank => ["Drive", "Aim", "Power", "Fire"],
        CreatureTask::Spaceling => ["Move", "Jump", "Grip", "Tool"],
        CreatureTask::SpacewarsShip => ["Turn", "Thrust", "Brake", "Wings"],
        CreatureTask::NesContra => ["Move X", "Aim Y", "Jump", "Fire"],
        CreatureTask::NesSmb2 => ["Move X", "Move Y", "Jump", "Grab/B"],
        CreatureTask::NesBubbleBobble => ["Move", "Jump", "Bubble", ""],
        CreatureTask::NesSmb3 => ["Move X", "Move Y", "Jump", "Run/B"],
        CreatureTask::NesLifeForce => ["Move X", "Move Y", "Fire/B", "Power/A"],
        CreatureTask::ClockDuck
        | CreatureTask::NesFalling
        | CreatureTask::NesSmb
        | CreatureTask::NesSmbGym => ["Move", "Jump", "Run", "Dive"],
    }
}

pub(super) fn write_sensory_table(
    out: &mut String,
    task: CreatureTask,
    untrained: &SensoryProfile,
    champion: &SensoryProfile,
    pop_mean: Option<&SensoryProfile>,
) {
    let heads = sensory_head_labels(task);
    let _ = writeln!(
        out,
        "### Brain Internals: Sensory Pathway Sensitivity (On-Manifold Permutation Mean |Δaction|)"
    );
    let _ = writeln!(out);
    let width = champion.pathways.first().map_or(4, |p| p.per_action.len());
    if width == 6 {
        let _ = writeln!(
            out,
            "| Pathway | Untrained | Champion (vs Init) | Pop Mean | Turn | Thrust | Brake | Wings | Cannon | Laser |"
        );
        let _ = writeln!(out, "|---|---:|---|---:|---:|---:|---:|---:|---:|---:|");
    } else if width == 3 {
        let _ = writeln!(
            out,
            "| Pathway | Untrained | Champion (vs Init) | Pop Mean | Champ {} | Champ {} | Champ {} |",
            heads[0], heads[1], heads[2]
        );
        let _ = writeln!(out, "|---|---:|---|---:|---:|---:|---:|");
    } else {
        let _ = writeln!(
            out,
            "| Pathway | Untrained | Champion (vs Init) | Pop Mean | Champ {} | Champ {} | Champ {} | Champ {} |",
            heads[0], heads[1], heads[2], heads[3]
        );
        let _ = writeln!(out, "|---|---:|---|---:|---:|---:|---:|---:|");
    }
    let mut order: Vec<SensoryPathway> = SensoryPathway::ALL.to_vec();
    order.sort_by(|a, b| {
        let va = champion.get(*a).map_or(0.0, |p| p.mean_l1);
        let vb = champion.get(*b).map_or(0.0, |p| p.mean_l1);
        vb.total_cmp(&va)
    });
    for pathway in order {
        let Some(c) = champion.get(pathway) else {
            continue;
        };
        let u = untrained.get(pathway).map_or(0.0, |p| p.mean_l1);
        let ratio = if u > 1e-6 {
            format!("{:.3} ({:.2}x)", c.mean_l1, c.mean_l1 / u)
        } else {
            format!("{:.3}", c.mean_l1)
        };
        let pm = pop_mean
            .and_then(|p| p.get(pathway))
            .map_or_else(|| "—".into(), |p| format!("{:.3}", p.mean_l1));
        let cols: Vec<String> = c.per_action.iter().map(|v| format!("{v:.3}")).collect();
        let _ = writeln!(
            out,
            "| `{}` | {:.3} | {} | {} | {} |",
            pathway.label(),
            u,
            ratio,
            pm,
            cols.join(" | "),
        );
    }
    let _ = writeln!(out);
}

fn fmt_delta_pct(val: f64, base: f64) -> String {
    let d = (val - base) * 100.0;
    format!("{:.1}% ({:+.1}pp)", val * 100.0, d)
}

fn write_lesion_table(out: &mut String, baseline: &BehaviorProfile, lesions: &[LesionReportRow]) {
    let _ = writeln!(
        out,
        "### Brain Internals: Closed-Loop Lesion Matrix (Whole-Episode Champion Knockouts)"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| Lesion | Exit% (Δ) | Both% (Δ) | Fall% (Δ) | Med s | JmpHz (Δ) | Flip/s (Δ) | Air% | Ledge% |"
    );
    let _ = writeln!(out, "|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    let base_jmp = baseline.controls.as_ref().map_or(0.0, |c| c.jump_press_hz);
    let base_flip = baseline
        .controls
        .as_ref()
        .map_or(0.0, |c| c.direction_flip_hz);
    let _ = writeln!(
        out,
        "| `intact` | {:.1}% | {:.1}% | {:.1}% | {} | {:.2} | {:.2} | {} | {} |",
        baseline.exit_rate * 100.0,
        baseline.both_doors_rate * 100.0,
        baseline.fall_rate * 100.0,
        opt_sec(baseline.median_exit_seconds),
        base_jmp,
        base_flip,
        pct(baseline.airborne_fraction),
        pct(baseline.ledge_fraction),
    );
    for row in lesions {
        let b = &row.behavior;
        let jmp = b.controls.as_ref().map_or(0.0, |c| c.jump_press_hz);
        let flip = b.controls.as_ref().map_or(0.0, |c| c.direction_flip_hz);
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} | {:.2} ({:+.2}) | {:.2} ({:+.2}) | {} | {} |",
            row.lesion.slug(),
            fmt_delta_pct(b.exit_rate, baseline.exit_rate),
            fmt_delta_pct(b.both_doors_rate, baseline.both_doors_rate),
            fmt_delta_pct(b.fall_rate, baseline.fall_rate),
            opt_sec(b.median_exit_seconds),
            jmp,
            jmp - base_jmp,
            flip,
            flip - base_flip,
            pct(b.airborne_fraction),
            pct(b.ledge_fraction),
        );
    }
    let _ = writeln!(out);
}

fn write_memory_dynamics_table(out: &mut String, units: &[MemoryUnitDynamics]) {
    let _ = writeln!(
        out,
        "### Brain Internals: Hybrid-{} Memory Unit Dynamics (Champion Rollouts)",
        units.len()
    );
    let _ = writeln!(out);
    let half = units.len() / 2;
    if half > 0 {
        let band_stats = |slice: &[MemoryUnitDynamics]| {
            let n = slice.len().max(1) as f64;
            let mean_gate = slice.iter().map(|u| u.mean_gate).sum::<f64>() / n;
            let mean_span = slice
                .iter()
                .map(|u| (u.gate_max - u.gate_min).max(0.0))
                .sum::<f64>()
                / n;
            let mean_rms = slice.iter().map(|u| u.activation_rms).sum::<f64>() / n;
            let active_flippers = slice.iter().filter(|u| u.sign_flip_hz >= 0.05).count();
            (mean_gate, mean_span, mean_rms, active_flippers, slice.len())
        };
        let (fa, _, fr, ff, fn_) = band_stats(&units[..half]);
        let (sa, sspan, sr, sf, sn) = band_stats(&units[half..]);
        let _ = writeln!(
            out,
            "- Fast Leaky (`u00..u{:02}`): mean α `{fa:.3}`, mean RMS `{fr:.3}`, flipping (≥0.05 Hz) `{ff}/{fn_}` | MGU Latch (`u{:02}..u{:02}`): mean z `{sa:.3}` (avg span `{sspan:.3}`), mean RMS `{sr:.3}`, flipping `{sf}/{sn}`",
            half - 1,
            half,
            units.len() - 1
        );
        let _ = writeln!(out);
    }
    let _ = writeln!(
        out,
        "| Unit | Type | Bias | Mean z | z [min..max] | Eff. t½ | Act RMS | Mean Act | Flip Hz | ->actor RMS |"
    );
    let _ = writeln!(out, "|---|---|---:|---:|---|---:|---:|---:|---:|---:|");
    // When there are more than 16 units, show the 8 most dynamic/active from
    // each half (fast leaky and MGU latch) in index order; JSON retains all units.
    let selected: Vec<&MemoryUnitDynamics> = if units.len() > 16 {
        fn pick_top(slice: &[MemoryUnitDynamics]) -> Vec<&MemoryUnitDynamics> {
            let mut ranked: Vec<&MemoryUnitDynamics> = slice.iter().collect();
            ranked.sort_by(|a, b| {
                b.sign_flip_hz
                    .total_cmp(&a.sign_flip_hz)
                    .then_with(|| b.activation_rms.total_cmp(&a.activation_rms))
                    .then_with(|| a.unit.cmp(&b.unit))
            });
            ranked.truncate(8);
            ranked.sort_by_key(|u| u.unit);
            ranked
        }
        let mut rows = pick_top(&units[..half]);
        rows.extend(pick_top(&units[half..]));
        rows
    } else {
        units.iter().collect()
    };
    for u in selected {
        let kind = if u.unit < half { "leaky" } else { "mgu" };
        let _ = writeln!(
            out,
            "| `u{:02}` | {kind} | {:+.2} | {:.4} | {:.3}..{:.3} | {:.2}s | {:.3} | {:+.3} | {:.2} | {:.4} |",
            u.unit,
            u.gate_bias,
            u.mean_gate,
            u.gate_min,
            u.gate_max,
            u.effective_half_life_s,
            u.activation_rms,
            u.mean_activation,
            u.sign_flip_hz,
            u.fusion2_weight_rms,
        );
    }
    let _ = writeln!(out);
}

fn write_layer_table(out: &mut String, layers: &[LayerMetrics]) {
    let _ = writeln!(
        out,
        "### Brain Internals: Per-Layer Weight RMS, Drift & Spread"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| Layer | Init RMS | Champ RMS (ratio) | Drift (Archive 1->N) | Pop Spread |"
    );
    let _ = writeln!(out, "|---|---:|---|---:|---:|");
    for l in layers {
        let champ = match (l.champion_rms, l.rms_ratio) {
            (Some(rms), Some(ratio)) => format!("{rms:.4} ({ratio:.2}x)"),
            (Some(rms), None) => format!("{rms:.4}"),
            (None, _) => "—".into(),
        };
        let drift = l
            .drift_from_earliest_archive
            .map_or_else(|| "—".into(), |v| format!("{v:.4}"));
        let spread = l
            .population_spread
            .map_or_else(|| "—".into(), |v| format!("{v:.4}"));
        let _ = writeln!(
            out,
            "| `{}` | {:.4} | {} | {} | {} |",
            l.layer, l.untrained_rms, champ, drift, spread
        );
    }
    let _ = writeln!(out);
}

fn jump_precision_cols(b: &BehaviorProfile) -> (String, String, String) {
    if b.ground_jumps == 0 {
        return ("—".into(), "—".into(), "—".into());
    }
    let rise = match (b.apex_rise_bl_p10, b.apex_rise_bl_p50, b.apex_rise_bl_p90) {
        (Some(p10), Some(p50), Some(p90)) => format!("{p10:.1}/{p50:.1}/{p90:.1}"),
        _ => "—".into(),
    };
    (
        pct(b.partial_jump_fraction),
        pct(b.ceiling_bonk_fraction),
        rise,
    )
}

fn ctrl_cols(b: &BehaviorProfile) -> (String, String, String, String, String) {
    match &b.controls {
        Some(c) => (
            pct(c.goal_push_fraction),
            pct(c.run_fraction),
            pct(c.jump_fraction),
            format!("{:.2} ({})", c.jump_press_hz, pct(c.grounded_jump_fraction)),
            pct(c.dive_fraction),
        ),
        None => ("—".into(), "—".into(), "—".into(), "—".into(), "—".into()),
    }
}

fn write_spread_pct(out: &mut String, label: &str, s: &ScalarSpread) {
    let _ = writeln!(
        out,
        "| {} | {} | {} | {} | {} | {} | {} |",
        label,
        pct(s.min),
        pct(s.q1),
        pct(s.median),
        pct(s.q3),
        pct(s.max),
        pct(s.mean)
    );
}

fn write_spread_num(out: &mut String, label: &str, s: &ScalarSpread, decimals: usize) {
    let _ = writeln!(
        out,
        "| {} | {:.d$} | {:.d$} | {:.d$} | {:.d$} | {:.d$} | {:.d$} |",
        label,
        s.min,
        s.q1,
        s.median,
        s.q3,
        s.max,
        s.mean,
        d = decimals
    );
}

fn fmt_legs(b: &BehaviorProfile) -> String {
    b.failure_leg_counts
        .iter()
        .map(|(leg, count)| format!("leg {leg}: {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn pct(v: f64) -> String {
    format!("{:.1}%", v * 100.0)
}

fn opt_sec(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |s| format!("{s:.1}s"))
}

fn short_id(id: &str) -> &str {
    &id[..id.len().min(12)]
}
