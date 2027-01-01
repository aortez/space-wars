//! What ends an object's life, as the cartridge's own two instructions sequences say.
//!
//! The cheap world can already say who holds Mario (SMB-167), where a lift car will be
//! twenty frames from now (SMB-170, SMB-173) and what the level is about to hand him
//! (SMB-192's [`crate::loader`]). It could not say which of the bodies it is carrying are
//! about to stop existing, which is the difference between a world with enemies in it and a
//! world where enemies accumulate forever. SMB-193 read the two places that clear a slot in
//! play and measured both over 258 915 frames; this module is that reading, in the language
//! a bot runs.
//!
//! ## What this is and is not
//!
//! A transcription, not a fit. Every step is a line of `data/roms/smb.nes` (md5
//! `811b027eaf99c2def7b933c5208636de`), readable through
//! `python3 tools/smb-survey/rom/dis6502.py D67A D6D5`, and the census that scores it is
//! `cargo run -p smb-model --release --example death`. The two laws:
//!
//! * **the west arm** — `$D67A` clears the slot when the object's 16-bit X
//!   (`$006E,x:$0087,x`) is *strictly* west of `left − 73`, or `left − 72` for an id at or
//!   above `$0D`. The odd pixel is the whole point: the carry that `SBC #$48` at `$D68F`
//!   subtracts is the one `CPY #$05`/`CPY #$0d` left behind, and `CPY` compares **the id**,
//!   not the camera. SMB-193's first pass read it as a camera compare, and that one bug
//!   manufactured 736 frames in which a live object looked dead.
//! * **the fall** — `$EBA6` clears the slot when the Y high byte `$00B6,x` reads `$02`, for
//!   every id but `$0C`, **and only when bit 7 of `$03D1` is set** (SMB-207 corrects
//!   SMB-202's bit 6). Over the corpus 1 457 slot-frames carry that byte and 1 454 of them
//!   are id `$0C`; of the three that are not, `$03D1` reads 0, 3 or 7, so **this arm deletes
//!   nothing anywhere in the corpus** — and the window arm abstains on those three too (their
//!   X is 257 against a west bound of 192, 205 and 251), so **all three are unattributed**
//!   (SMB-207). A pit is still a guarantee — it is the *deleter* that is not the reason, and
//!   the block that deletes is opened by `LDX $0008`, the sprite loop's index, so a frame-end
//!   dump can never name the slot it judged.
//!
//! Three things this module deliberately does not claim. It does not speak for the frame
//! where an id goes to zero because the *level* restarted (76 of the corpus' 242 deaths, and
//! a rollout should call those the end of a run). It does not speak for the other eight
//! places that jump to the deleter `$C998` — `$CAF5` fires for id `$06` under a condition on
//! local scratch `$0023`, and `$D073` sits one instruction after the `$D071` the area-entry
//! path calls. And it is silent outside play mode: the 76 frames where the east arm says kill
//! and the object lives all read 0 in both camera bytes with `$0772 != 3`, which is the
//! object pass not running at all. [`verdict`] cannot see a mode byte, so its caller owns
//! that gate, exactly as [`crate::loader::FrameInput`] owns the `$071F` gate.
//!
//! ## The gate that comes before either arm
//!
//! `$D67A` is not called for every object. The class table at `$C892` picks a body per id,
//! and only some bodies tail into the test — see [`window_tested`]. An id with no path can
//! sit west of the bound indefinitely, and a simulator that applies the rule to everything it
//! sees will delete animals the game keeps.

/// The two camera edges a frame's object pass measures against, as the pair bytes read at
/// frame end: `$0071A:$0071C` for the left edge and `$0071B:$0071D` for the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Camera {
    /// `$0071A:$0071C`, the pixel at the left edge of the screen.
    pub left: u16,
    /// `$0071B:$0071D`, the pixel at the right edge. Not a second quantity: `$B038`-`$B049`
    /// stores `left + 255`.
    pub right: u16,
}

/// One object, as the object pass sees it: the bytes the deleter does not touch, plus the
/// state byte the east arm consults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object {
    /// `$0016,x`, the id. Kind 0 is a Koopa; callers gate on slot enable separately.
    pub id: u8,
    /// `$0087,x:$006E,x`, absolute X.
    pub x: u16,
    /// `$00B6,x`, the Y high byte — the byte `$EBA6` compares against `$02`.
    pub y_page: u8,
    /// `$001E,x`, the float/state byte. `$05` exempts from the east arm.
    pub state: u8,
}

/// Why a slot is about to be cleared. A rollout should name the cause rather than let a body
/// vanish quietly: an unexplained empty slot is the failure mode this project keeps hitting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// $9708 removes pipe occupants when the warp-zone message is drawn.
    WarpZone,
    /// $BA43: a dormant Bullet Bill is outside the launch band.
    CannonOffscreen,
    /// $BA5B: a dormant Bullet Bill is too close to Mario to launch.
    CannonNear,
    /// $CAF5 releases a flattened Goomba when its slow timer reaches $0e.
    StompExpired,
    /// `$D6B0 BMI $D6D2`: X is strictly west of the west bound.
    WestEdge,
    /// `$D6BA` falls through: X is at or past the east bound and nothing exempts it.
    EastEdge,
    /// `$EBA4 BNE` falls through: `$00B6,x == $02` and the id is not `$0C`.
    FellBelow,
}

/// `$D67A`'s own arithmetic, run rather than reasoned about.
///
/// Returns `(west, east)` exactly as the routine leaves them in `$0000`/`$0001` and
/// `$0002`/`$0003`. They are computed together because they are not independent: the carry
/// that the east bound's `ADC #$48` at `$D69D` adds is the one the *west* bound's high-byte
/// `SBC #$00` at `$D696` left, so an object's east limit depends on its own id and on whether
/// the camera is more than 72 px into the level.
#[must_use]
pub fn bounds(left: u16, right: u16, id: u8) -> (u16, u16) {
    // $d680  LDA $071c
    let mut a = (left & 0xFF) as u8;
    // $d685  CPY #$05 : C = (id >= $05), Z = (id == $05)
    let mut c = id >= 0x05;
    if id == 0x05 {
        // $d68d  ADC #$38 -- and no ADC #$00 follows for the high byte, which is why ids
        // $05/$0D jump 256 px east once the camera's low byte reaches $C7.
        (a, c) = adc(a, 0x38, c);
    } else {
        // $d689  CPY #$0d : C = (id >= $0D)
        c = id >= 0x0D;
        if id == 0x0D {
            (a, c) = adc(a, 0x38, c);
        }
    }
    // $d68f  SBC #$48 -> $01, and $d696 SBC #$00 -> $00.
    let (west_lo, c) = sbc(a, 0x48, c);
    let (west_hi, c) = sbc((left >> 8) as u8, 0x00, c);
    // $d69d/$d6a4: the east bound, carry-in from the borrow that high SBC just did.
    let (east_lo, ce) = adc((right & 0xFF) as u8, 0x48, c);
    let (east_hi, _) = adc((right >> 8) as u8, 0x00, ce);
    (
        u16::from(west_hi) << 8 | u16::from(west_lo),
        u16::from(east_hi) << 8 | u16::from(east_lo),
    )
}

/// `ADC` with the carry out, the way the 6502 leaves it.
fn adc(a: u8, m: u8, c: bool) -> (u8, bool) {
    let sum = u16::from(a) + u16::from(m) + u16::from(c);
    (sum as u8, sum > 0xFF)
}

/// `SBC` with the carry out, where carry means *no borrow*.
fn sbc(a: u8, m: u8, c: bool) -> (u8, bool) {
    let diff = i32::from(a) - i32::from(m) - i32::from(!c);
    (diff as u8, diff >= 0)
}

/// The 6502's own comparison: `CMP` the low byte, `SBC` the high byte, branch on `BMI`.
///
/// That is a *signed* test on the 16-bit difference, so it is not the same as `x < bound`
/// once the bound has wrapped below zero — which happens for every id at a camera under 73,
/// and permanently for ids `$05`/`$0D` at a camera whose low byte is `$C7` or more.
fn strictly_less(x: u16, bound: u16) -> bool {
    let (_, borrow_lo) = sbc((x & 0xFF) as u8, (bound & 0xFF) as u8, true);
    let (hi, _) = sbc((x >> 8) as u8, (bound >> 8) as u8, borrow_lo);
    hi & 0x80 != 0
}

/// The exemptions at `$D6BC`-`$D6D0`: state `$05`, or ids `$0D`, `$30`, `$31`, `$32`.
///
/// They sit **after** the east test's branch, so they protect an object from the east arm
/// only. The west arm's `BMI` jumps straight to the deleter and never looks at them.
#[must_use]
pub fn east_exempt(state: u8, id: u8) -> bool {
    state == 0x05 || matches!(id, 0x0D | 0x30 | 0x31 | 0x32)
}

/// Whether the fall arm of `$EBA6` is armed at all: **bit 7 of `$03D1`**.
///
/// `$EBA6` is not a routine. It is the `JSR $C998` three instructions into a block at `$EB64`
/// that peels bits off `$03D1` with `PLA / LSR A / PHA / BCC`, drawing one sprite part per set
/// bit, and the last shift is the `BCC` that decides whether slot `$08`'s object may be deleted
/// for having fallen out of the world (SMB-202). The byte is global, which is why the gate is an
/// argument here and not a field of [`Object`], which describes one slot.
///
/// Set on 831 of the corpus's 259 835 frames.
#[must_use]
pub const fn fall_armed(sprite_bits: u8) -> bool {
    sprite_bits & 0x80 != 0
}

/// `$EBA0`-`$EBA6`: `$00B6,x == $02` clears the slot for every id but `$0C`, which is allowed
/// to fall on through the band to Y 1 054 and past it — **and only with the arm armed**.
///
/// `fall_armed` is [`fall_armed`]`($03D1)` for the frame being judged. Handing `true` without
/// reading the byte is the mistake this signature exists to prevent: it claims a deletion on
/// every one of the 1 457 live slot-frames that read Y page `$02`, and the game deletes none of
/// them — the 7 frames where a live slot has Y `$02` *and* the byte is nonzero read 0, 3 or 7,
/// never with bit 7 either (SMB-207, over the 920-dump basis: bit 6 on 831 frames, bit 7
/// on 736, and the three Y-page-`$02` deaths read `$07`, `$03` and `$00`).
///
/// One more reason no caller can hand this honestly today: the block at `$EB64` opens
/// `LDX $0008`, so the slot it judges is the sprite-part loop's index at that moment and
/// not the slot an object pass is on. A frame-end dump shows `$0008` = 5 on all three of
/// the deaths SMB-204 could not attribute, which says nothing about what the block saw.
#[must_use]
pub fn fell_below(y_page: u8, id: u8, fall_armed: bool) -> bool {
    fall_armed && y_page == 0x02 && id != 0x0C
}

/// Whether `$D67A` runs for this id at all.
///
/// `$C882` picks a class body from the table at `$C892`, indexed 0 for `id < $15` and
/// `id − $14` above it, and the body either tail-jumps into the window test or it does not:
///
/// | ids | body | into the test |
/// |---|---|---|
/// | `$00`-`$14` | `$C8E0` | `$C902 JMP $D67A` |
/// | `$15` | `$C935` | `$C944` |
/// | `$1B`-`$22` | `$C947` | `$C94A` |
/// | `$24`-`$2A` | `$C965` | `$C97F` |
/// | `$2B`/`$2C` | `$C94D` | `$C962` |
/// | `$2E` | `$BC85` | its tail `$BCA7`, which calls it at `$BCE7` under a `$0023 >= 6` guard |
/// | `$32` | `$B8BA` | its tail `$B8D2`, which calls it at `$B908` |
/// | `$16` | `$D295` | never |
/// | `$17`-`$1A` `$23` `$30` `$33` | `$C8D6`, which is an `rts` | never |
/// | `$31` `$35` | `$D2D9`, `$C8D7` | never |
/// | `$2D` `$2F` `$34` | `$D065`, `$B94B`, `$B7A4` | never — and each tails into `$C998` itself |
///
/// Id `$33` is the exception with no body: its class body is the `rts`, but a separate loop
/// over the slots tests `id == $33` at `$BA1C` and calls the test for it at `$BA20`. SMB-193
/// walks all of this in `evidence/SMB-193/bodies2.py`; the set below is that walk's answer,
/// and the guard on `$2E` is treated as satisfied.
#[must_use]
pub const fn window_tested(id: u8) -> bool {
    id < 0x16
        || (id >= 0x1B && id <= 0x22)
        || (id >= 0x24 && id <= 0x2C)
        || id == 0x2E
        || id == 0x32
}

/// Whether `$D67A` returns without a verdict because of the id test at `$D67C`.
///
/// Id `$14` — the only id the routine exempts by name — reaches `BEQ $D6D5` and an `rts`, so
/// neither arm is computed for it.
const ID_EXEMPT: u8 = 0x14;

/// `$D67A` alone: the two window arms, with no opinion about the fall.
///
/// Split out of [`verdict`] because the two are measured apart. The census wants to say "no
/// live object was ever west of its bound" without the unrelated fall test muddying the
/// count, and a rollout that deletes on the fall has to know the west arm said nothing first.
///
/// **An id of `$00` is judged, not excused.** The bail that used to sit here read an id of 0 as
/// an empty slot. That is a caller's question -- emptiness is the enable byte `$000F,x`, which is
/// what [`crate::profile::ENEMY_ACTIVE`] is and what our own reader gates on -- answered inside a
/// rule that never asks it: `$D67A` reads the id only for the class gate and for the `$14`
/// exemption below, and the class gate admits 0, because every id under `$15` takes the class
/// body at `$C8E0`, which tail-jumps into the test ([`window_tested`]). SMB-360 measured enabled
/// `id $00` slots walking at -0.500 px/frame across 13 runs in both 1-1 and 1-2, and SMB-363's
/// 1-2 leg ended with one 11 px east, so an abstention here is a body the model refuses to age.
/// A caller that wants the empty slot skipped has to say so on the enable byte, as
/// `crates/smb-model/examples/death.rs` already does twice.
#[must_use]
pub fn window_verdict(obj: &Object, cam: Camera) -> Option<Cause> {
    if !window_tested(obj.id) {
        return None;
    }
    window_call(obj, cam)
}

/// Judge a known call to `$D67A`, after its caller has resolved dispatch.
/// The cannon pass reaches this routine for `$33` outside the ordinary class loop.
#[must_use]
pub fn window_call(obj: &Object, cam: Camera) -> Option<Cause> {
    if obj.id == ID_EXEMPT {
        return None;
    }
    let (west, east) = bounds(cam.left, cam.right, obj.id);
    if strictly_less(obj.x, west) {
        return Some(Cause::WestEdge);
    }
    (!strictly_less(obj.x, east) && !east_exempt(obj.state, obj.id)).then_some(Cause::EastEdge)
}

/// One frame's verdict for one object, taken at the moment its class body reaches the window
/// test, plus the fall test that runs later in the same frame.
///
/// `None` means "this frame does not clear the slot", which is not a promise about the next:
/// the west arm kills on the frame the world moves, not the frame the body gets there — see
/// the forward rule in the example. Callers own the play-mode gate and the empty slot.
///
/// **Call it after you have moved the body, not before.** Given next frame's X and next
/// frame's camera the rule is exact — 1 212 of 1 212 frames within 5 px of the bound, and it
/// promises no deletion that the cartridge does not deliver, 0 over-calls in 271 204
/// slot-frames (SMB-194). Given only the frame it is called on and a remembered velocity it
/// is wrong on 208 of those same 1 212, 109 of them as an over-call, and all 208 are the
/// body changing its own step: never the camera (SMB-195). A rollout steps its bodies before
/// it asks whether they exist, so the exact form costs it nothing.
///
/// `fall_armed` belongs to the caller for the same reason the mode byte does: it is a byte of
/// the frame and not of the object. Pass [`fall_armed`]`($03D1)`, or `false` to ask the window
/// alone, which is what [`window_verdict`] is for.
#[must_use]
pub fn verdict(obj: &Object, cam: Camera, fall_armed: bool) -> Option<Cause> {
    window_verdict(obj, cam)
        .or_else(|| fell_below(obj.y_page, obj.id, fall_armed).then_some(Cause::FellBelow))
}

/// The bytes `$C998` zeroes when it clears a slot: three page-zero bytes indexed by the slot
/// and five absolute-indexed ones, all written as `base + x` for the slot's index.
///
/// It leaves X and Y **alone**, which is why a dump's death frame still carries the body's
/// last position and why SMB-193 could measure the bound at all.
pub const CLEARED: [u16; 8] = [
    0x000F, 0x0016, 0x001E, 0x0110, 0x0125, 0x03C5, 0x078A, 0x0796,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn west_bound_is_73_below_id_0d_and_72_at_or_above() {
        // CPY leaves carry clear for an id below $0D, so SBC subtracts $48 + 1.
        for id in [0x02_u8, 0x03, 0x06, 0x07, 0x0C] {
            assert_eq!(bounds(500, 820, id).0, 500 - 73, "id ${id:02X}");
        }
        for id in [0x0E_u8, 0x11, 0x12, 0x25, 0x28, 0x29, 0x32] {
            assert_eq!(bounds(500, 820, id).0, 500 - 72, "id ${id:02X}");
        }
    }

    #[test]
    fn the_two_added_ids_wrap_without_a_high_byte_correction() {
        // ADC #$38 with no ADC #$00 after it: below the wrap the bound is left - 16, above it
        // the low byte has rolled and the high byte was never told, so left - 271.
        assert_eq!(bounds(300, 620, 0x05).0, 300 - 16);
        assert_eq!(bounds(500, 820, 0x0D).0, 500 - 271);
        assert_eq!(bounds(300, 620, 0x0D).0, 300 - 16);
    }

    #[test]
    fn the_east_bound_costs_one_pixel_when_the_west_subtraction_borrows() {
        // A camera at or under the bound's magnitude leaves carry clear out of $D696, and
        // that carry is what the east bound's ADC adds.
        assert_eq!(bounds(500, 820, 0x06).1, 820 + 73);
        assert_eq!(bounds(500, 820, 0x28).1, 820 + 73);
        assert_eq!(
            bounds(20, 340, 0x06).1,
            340 + 72,
            "a borrow at $D696 costs the east its 1"
        );
    }

    #[test]
    fn on_the_bound_is_alive_and_one_pixel_west_is_not() {
        let (west, _east) = bounds(500, 820, 0x06);
        assert_eq!(west, 427);
        assert!(
            !strictly_less(427, west),
            "the arm branches on BMI, so equal is inside"
        );
        assert!(strictly_less(426, west));
        assert!(!strictly_less(428, west));
    }

    #[test]
    fn the_signed_test_survives_a_wrapped_bound() {
        // At a camera of 20 the bound is 20 - 73, i.e. below zero: every on-screen X reads as
        // east of it, which is the ROM's behaviour and not a bug in this transcription.
        let (west, _east) = bounds(20, 340, 0x06);
        assert_eq!(
            west,
            (20_u16.wrapping_sub(73)),
            "the bound is negative as a 16-bit value"
        );
        assert!(!strictly_less(300, west));
        assert!(
            strictly_less(1, west.wrapping_add(0x80)),
            "half a world west reads as west"
        );
    }

    #[test]
    fn exemptions_protect_the_east_arm_only() {
        let cam = Camera {
            left: 500,
            right: 820,
        };
        let (west, east) = bounds(cam.left, cam.right, 0x0D);
        assert!(east_exempt(0x00, 0x0D));
        let inside = Object {
            id: 0x0D,
            x: (west + east) / 2,
            y_page: 1,
            state: 0,
        };
        assert_eq!(verdict(&inside, cam, true), None);
        let past_east = Object {
            id: 0x0D,
            x: east,
            y_page: 1,
            state: 0,
        };
        assert_eq!(
            verdict(&past_east, cam, true),
            None,
            "id $0D is exempt from the east arm"
        );
        let past_west = Object {
            id: 0x0D,
            x: west - 1,
            y_page: 1,
            state: 5,
        };
        assert_eq!(
            verdict(&past_west, cam, true),
            Some(Cause::WestEdge),
            "state $05 does not reach the west arm"
        );
    }

    #[test]
    fn id_14_is_the_only_id_the_routine_exempts() {
        let cam = Camera {
            left: 500,
            right: 820,
        };
        let far_west = Object {
            id: 0x14,
            x: 1,
            y_page: 1,
            state: 0,
        };
        assert_eq!(
            verdict(&far_west, cam, true),
            None,
            "id $14 reaches `BEQ $D6D5` and an `rts`: neither arm is computed for it"
        );

        // The name of this test used to read "...and empty slots are not either", and asserted a
        // slot whose id is $00 sits outside the rule. That was the caller's question -- whether a
        // slot is enabled is `$000F,n`, a byte this module does not read -- written down as the
        // routine's. `$D67C` exempts one id by name, `$14`; the class gate at `$C882` admits
        // everything under `$15` to the body at `$C8E0`, which tail-jumps into the test, so an id
        // of $00 is judged. SMB-360 measured enabled id-$00 slots walking at -0.500 px/frame, and
        // SMB-363's 1-2 leg ended with one 11 px east of him: an abstention here is a body the
        // model refuses to age.
        let id_zero = Object {
            id: 0,
            x: 0,
            y_page: 9,
            state: 0,
        };
        assert_eq!(
            verdict(&id_zero, cam, true),
            Some(Cause::WestEdge),
            "x $0000 is west of a camera at 500, and id $00 is not exempt"
        );

        // Same class body, therefore same bounds, therefore same verdict at the same pixel. This
        // is the claim that outlives the bail: `id $00` is not a special object, it is an object
        // whose kind byte has not been written yet.
        let zero = bounds(cam.left, cam.right, 0);
        let goomba = bounds(cam.left, cam.right, 0x06);
        assert_eq!(
            zero, goomba,
            "id $00 and id $06 both take the class body at $C8E0"
        );
        let past_east = |id| {
            verdict(
                &Object {
                    id,
                    x: zero.1,
                    y_page: 1,
                    state: 0,
                },
                cam,
                false,
            )
        };
        assert_eq!(past_east(0), past_east(0x06));
        assert_eq!(past_east(0), Some(Cause::EastEdge));
    }

    #[test]
    fn an_untested_id_sits_west_and_lives() {
        let cam = Camera {
            left: 500,
            right: 820,
        };
        for id in [0x17_u8, 0x1A, 0x23, 0x30, 0x33] {
            assert!(!window_tested(id), "id ${id:02X}");
            let west_of_everything = Object {
                id,
                x: 3,
                y_page: 1,
                state: 0,
            };
            assert_eq!(verdict(&west_of_everything, cam, true), None);
        }
        assert!(window_tested(0x2E), "id $2E through its tail at $BCA7");
        assert!(window_tested(0x32), "id $32 through its tail at $B8D2");
    }

    #[test]
    fn falling_out_of_the_world_kills_everything_but_id_0c() {
        assert!(fell_below(0x02, 0x06, true));
        assert!(!fell_below(0x02, 0x0C, true), "the one id $EBA9 spares");
        assert!(
            !fell_below(0x03, 0x06, true),
            "the test is == $02, not >= $02"
        );
        assert!(!fell_below(0x01, 0x06, true));
        // SMB-207: $EBA6 sits behind the BCC that takes the EIGHTH `LSR A` of the peel
        // block, which is bit 7. Unarmed, the byte is nothing.
        assert!(
            !fell_below(0x02, 0x06, false),
            "unarmed, Y $02 is not a death"
        );
        assert!(fall_armed(0x80) && fall_armed(0xFF));
        // The regression SMB-207 exists for: bit 6 arms a sprite part at `$EB8C` and
        // nothing else, and calling it the fall gate is the error this test now forbids.
        assert!(
            !fall_armed(0x40),
            "$EB66 loads $03D1 and peels eight times; the BCC at $EB95 is the eighth, so \
             the gate is bit 7 and bit 6 is only the sprite part at $EB8C"
        );
        assert!(
            !fall_armed(0) && !fall_armed(3) && !fall_armed(7),
            "the three values $03D1 actually reads on a frame where a slot has Y page $02"
        );
    }

    #[test]
    fn the_deleter_clears_position_to_nobody() {
        assert!(
            !CLEARED.contains(&0x006E),
            "$C998 leaves X alone - the gift"
        );
        assert!(!CLEARED.contains(&0x0087));
        assert!(CLEARED.contains(&0x0016) && CLEARED.contains(&0x001E));
    }
}
