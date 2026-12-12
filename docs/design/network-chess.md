# Chess between stations

Design for [#876](https://github.com/aortez/space-wars/issues/876), the
first game to use [Stations](../stations.md) (#875).
[Standalone chess](../chess-standalone.md) describes the game available
today.

The Chess menu, board, clocks and computer players use the Stations
worker and a separate checkpoint. Graphical tests exercise two clients
over loopback. A temporary Pi kiosk build completed timed games over Wi-Fi
on two Picades and on a Picade paired with a HyperPixel Clock. In each
game the players rejoined after a Wi-Fi disconnect, resumed the same
position and finished with matching histories, results and clock balances.
The checks used the control API to operate the visible menus and boards.

## Decisions for play

- Each cabinet keeps **one network game total**, whoever the opponent is.
  **Continue Game** keeps its local game independently.
- Each station sees its own colour at the bottom, with its clock nearest
  it. Local chess keeps White at the bottom.
- Either player's pause or disconnection stops both clocks. Time already
  spent on the turn still counts. These are friendly games.

## Starting and returning

The menu has two ways back to a game. **Continue Game** opens the
local save. **Station Game** opens the one network save, showing the
opponent, local colour, turn and connection state. If the opponent is away,
the player can still see the board. Show a finished result until dismissed,
including when two computers played. Keep an unacknowledged result for
delivery even after leaving the board. Never start a rematch automatically.

Once joined, choose **New Game**, the other station, the local player
(person or computer and level), local colour and one of the existing time
controls. The other station sees the terms and chooses its own player
before accepting. Each may decline or back out. An invitation can raise a
notice while the Clock or another game runs. Only local input opens Chess.
Tie each response to the invitation and connected pair. Expire it on
departure. If both propose at once, cancel both and invite a retry.

Ask **Replace station game?** on each cabinet that would lose an unfinished
game, an undelivered result or an unreadable save. Name the old opponent
if known and default to Back. An invitation, refusal or expiry leaves the
old save alone. Stage the new terms until both have accepted and confirmed
any replacement. Each side then atomically installs its own new game and
reports ready. Wait for both before starting White's clock. An interrupted
start may leave one station waiting for the other to finish saving. Never
silently replace the other station's file or restore an old game over a
newer one.

Rejoin through Stations as usual, then select **Station Game** on each
side. Match the saved game ID and complementary seats after local consent.
A name or address alone cannot resume a game. A changed host is fine. If
one side has replaced its game, keep the remaining copy, show that the
games differ and offer a fresh invitation.

## Board and controls

Use the board's existing `WhiteAtBottom` and `BlackAtBottom` orientations.
Rotate the layout, hit testing, cursor steps, highlights, move animation
and promotion choices together. Keep pieces and text upright. Square names
stay absolute. On Black's screen the bottom left is h8 and the control for
e2 is still `gameplay.chess.square.e2`.

Each cursor stays local. Only the station that owns the turn can move or
claim a draw. Run a computer search only on its own station, at its chosen
level. Hold searches during a pause. A station game between computers can
be timed and saved, unlike local **Watch Computers**.

Add a nullable station section to `chess=` status with opponent, local
colour, connection state, who paused and any pending delivery or save
failure. Keep `side_to_move`, `actions`, `result` and `clock.running` useful
on both clients. Expose invitations, replacement, resume and retry through
the same controls that taps reach. Use a short board notice such as
“Apart” or “Waiting” and put the full station name on the menu.

## Turn protocol

The Stations host routes typed messages between two accepted members,
including two guests. Bind the sender to the connection. A third station
can relay without playing. Change the Stations wire version and keep its
1,024-byte record limit including the newline. Send only moves and other
game actions during play, plus acknowledgements and pause or ready state.
No cursor, board image or remote UI command crosses the connection.

1. Agree a fresh game ID, colours, players, seed and preset. Always start
   from the standard position. Use the same ID for `Game`'s session after
   every restart.
2. An action names that game and the expected action count, its actor,
   move or ending, and elapsed time if timed. Check the sender's seat and
   revision before applying it to a candidate game with `Game::apply` or
   `Game::run_out_of_time`. Preserve promotion and a draw claim's intended
   move. Never play the intended move on a successful claim.
3. Save locally before sending. The receiver independently validates and
   saves before acknowledging. A failed write holds play and offers retry.
   A repeated identical action gets another acknowledgement without
   another move or increment. Report conflicting, malformed, illegal,
   out-of-turn and wrong-game actions without changing the saved game.
4. Wait for agreement on the new revision before handing over the turn.
   This keeps at most one action outstanding. In an untimed game the player
   already on move may save that one move while apart. A timed game holds
   input while apart. Deliver any action already saved when the link failed,
   including a terminal action, on reunion.

Local rules allow an off-turn resignation. To avoid two simultaneous
writers, save the request locally and send it to the station on move. It can
commit the resignation for that revision only if no action has won the
race. Otherwise show the newer position and ask again if play continues.
Accept a returned resignation on one's own behalf only if it matches
that saved request. While apart, wait to resign off turn. There are no
draw offers or take-backs.

## Clocks

Use Off, 3+2, 5+3, 10+5 or 15+10. The station on move counts its own
player's active simulation time, including computer thinking, promotion
and confirmation dialogs. The other display can estimate remaining time.
Only the owner can declare its timeout. Neither network delay nor a remote
display reaching zero awards a win.

Opening Chess's menu, pausing the client, leaving Chess or detecting a
lost link holds play. Send a hold when possible. The mover stops on local
hold, receipt of the peer's hold or detection of loss, whichever comes
first. Stations currently allows 12 seconds of silence before declaring
a lost link. While apart, the remote clock freezes its last estimate.
Reconcile it with the mover’s elapsed time when the stations rejoin.
Save the partial turn locally and resume only after both
sides are ready on the same revision. A hard kill can lose time since the
last successful save, as in local chess.

Report total active milliseconds since the start of the turn, including
all segments before pauses. Deduct once from the balance at turn start.
For example, at 5+3, playing for 8 seconds, pausing for a minute and
playing for 4 more seconds leaves 291 seconds after the move. The other
clock stays at 300.

Accept a timed move only for elapsed time below the available balance.
Add the preset increment once for a move. Claims and resignations add
nothing. At zero, cap elapsed time at the balance and submit a timeout so
the engine can also judge insufficient mating material. Reject missing,
overflowing or contradictory times, a premature timeout and a time on an
untimed action. Hold for resynchronization on a clock conflict. Accept a
plausible duration even if the remote estimate differs. This assumes a
trusted LAN.

## Checkpoints and recovery

Keep a versioned `chess-station-game.json` beside `chess-game.json` in the
client config directory. Give it a separate writer and error state. Leave
the local save format and its requirement for a human intact. The network
checkpoint must support two computers. Keep agreed terms, local seat,
ordered actions with their elapsed times, partial turn time and delivery
state. Only agreed terms and committed actions belong in the shared
history. Derive board, outcome and clock balances by replay. The local
checkpoint reader alone cannot check those balances. For example, a
5+3 game after two White moves can pass its checks with 400 seconds
left for White, even though the maximum is 306.

On reconnect compare both revision and a digest of the canonical shared
history. Two legal lines, `g1f3 g8f6 b1c3 b8c6` and
`b1c3 b8c6 g1f3 g8f6`, have identical final FEN and action count. They
have different histories, which matter for repetition claims.

For one missing action, send the checkpoint's final action with its prior
history digest. Verify the common prefix, sender and clocks, then replay
through the normal receive path. This fits one record even for a long
game. A larger gap violates the one-outstanding-action rule. Treat it,
divergence, a bad save or inconsistent terms as a conflict. Preserve both
copies and explain the problem. Never pick a winner by file age or higher
revision alone. When histories agree, reconcile the active player's saved
partial time separately before resuming.

### A repeatable recovery check

Play `f2f3 e7e5 g2g4 d8h4` at 5+3 with 12 seconds per move. At each
move try restarting both sides after the sender saves, after the receiver
saves but before acknowledgement, at both points or at neither. That gives
256 combinations. Resend the action, then try it with one extra millisecond.
The first retry must be harmless and the second refused. Both sides must
finish with four actions, Black delivering mate and 282 seconds each.

## Implementation and qualification

1. Start with two in-memory games and a network checkpoint codec. Test a
   move, restart before send, restart after receipt before acknowledgement,
   duplicate delivery, divergent histories, conflicting clocks, a failed
   write, off-turn resignation racing a move and two computers resuming.
   Verify the local save stays byte-for-byte unchanged.
2. Add routing and invitation handling to Stations. Exercise two processes,
   then two guests with a third client hosting. Cover stale invitations,
   replacement cancellation, disconnects, incompatible versions and a test
   peer sending each invalid action.
3. Connect the Chess menu, board, computer, clocks and control API. Play
   full games in each colour with two real clients. Include timeout, pause
   mid-turn, resignation, claim with intended move and computer vs computer.
   Restart either client on each colour's turn and check both histories and
   clocks after every recovery.
4. Check both renderers at 800×480, 1024×768 and 480×800, including touch
   and directional input as Black. On Wi-Fi, finish a game on two Picades
   and another on a Picade and HyperPixel Clock, dropping and restoring the
   connection mid-game in each. Record hardware results separately and
   update the standalone guide with the shipped controls.
