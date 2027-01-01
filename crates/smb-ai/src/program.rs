//! The button-script DSL, which both instruments now speak and one parser defines.
//!
//! `RB40,JB20,RB27,JB44,N40,LB14,RB30` is forty frames of RIGHT and B, twenty frames of A
//! and B, twenty-seven more of RIGHT and B, and so on: one letter for the direction (`R`,
//! `L`, `U`, `D`), `J` for A, `N` for nothing, an optional `B` riding beside the direction
//! *before* the count, and a frame count that defaults to one.
//!
//! `ramwatch` has taken this script since it was written, and every `CMD.<tape>.txt` beside
//! a recorded run in the study folders holds the exact command line that recorded it. So the
//! DSL is not a convenience: for several hundred recorded programs it is the *only*
//! surviving description of the buttons, because a ramwatch dump records the machine's side
//! and not the presses. That is why it was worth moving here from inside `ramwatch.rs`,
//! where it could only ever drive `ramwatch`: a program the corpus can record and the
//! rollout cannot press is a specimen that can never be compared, and comparing a rollout
//! with a recording is what `--lead` exists to make possible. One grammar now means a
//! recorded `CMD` line runs on either instrument — `ramwatch` to watch the machine, `replay
//! --program` to watch the machine and the shadow part company.
//!
//! Bits are [`ControllerButtons`]' own (RIGHT `0x80`, LEFT `0x40`, DOWN `0x20`, UP `0x10`,
//! B `0x02`, A `0x01`), not the pad's wire order: `docs/smb-facts.md` "Buttons" is the row
//! that says which byte holds which convention, and mixing them is how a script that walks
//! east ends up walking west.

use engine_nes::ControllerButtons;

/// Parse a button script into one [`ControllerButtons`] per frame.
///
/// Errors name the part that failed, because these strings are usually typed against a
/// recorded run and a silent one-frame slip in a jump timing is invisible in the output.
pub fn parse(text: &str) -> Result<Vec<ControllerButtons>, String> {
    let mut out: Vec<ControllerButtons> = Vec::new();
    for part in text.split(',').filter(|part| !part.is_empty()) {
        let (letter, rest) = part.split_at(1);
        // A `B` rides beside the direction, before the count: `RB7` is seven frames of
        // RIGHT and B together, which is the fast clock and the byte-24 ceiling.
        let running = rest.starts_with(['b', 'B']);
        let count = if running { &rest[1..] } else { rest };
        let repeats: usize = if count.is_empty() {
            1
        } else {
            count
                .parse()
                .map_err(|_| format!("the program wants counts in {part}"))?
        };
        let mut bits = match letter.to_ascii_uppercase().as_str() {
            "R" => ControllerButtons::RIGHT,
            "L" => ControllerButtons::LEFT,
            "U" => ControllerButtons::UP,
            "D" => ControllerButtons::DOWN,
            "J" => ControllerButtons::A,
            "N" => ControllerButtons::NONE,
            other => return Err(format!("the program does not know {other}")),
        };
        if running {
            bits = bits.union(ControllerButtons::B);
        }
        out.resize(out.len() + repeats, bits);
    }
    if out.is_empty() {
        return Err("the program is empty".to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_a_optional_b_and_a_count_make_one_run() {
        let program = parse("RB40,JB2,N3,L,J1").expect("a well-formed script");
        assert_eq!(program.len(), 40 + 2 + 3 + 1 + 1);
        assert_eq!(program[0], ControllerButtons::RIGHT | ControllerButtons::B);
        assert_eq!(program[39], ControllerButtons::RIGHT | ControllerButtons::B);
        assert_eq!(program[40], ControllerButtons::A | ControllerButtons::B);
        assert_eq!(program[42], ControllerButtons::NONE);
        assert_eq!(program[44], ControllerButtons::NONE);
        // `N3` is three frames of nothing, at 42, 43 and 44, so the lone `L` lands at 45:
        // the counts are frames, not part numbers, and a reader who mistakes one for the
        // other is a frame off in a jump timing, which is the error this grammar exists to
        // make impossible to hide.
        assert_eq!(program[45], ControllerButtons::LEFT);
        assert_eq!(program[46], ControllerButtons::A);
    }

    #[test]
    fn a_b_only_rides_beside_a_direction_and_an_empty_script_is_an_error() {
        // `B` alone is not a letter in this grammar, so it cannot quietly mean "hold B":
        // every frame of a script says what it presses, including the ones that press
        // nothing, which are `N` and not a gap.
        assert!(parse("B10").is_err());
        assert!(parse("").is_err());
        assert!(parse(",,  ").is_err());
    }

    #[test]
    fn a_bad_count_or_letter_names_the_part_that_failed() {
        assert!(parse("R30,Jb2a,R2").unwrap_err().contains("Jb2a"));
        assert!(parse("R30,X2").unwrap_err().contains('X'));
    }
}
