# Standalone chess

`scenario-chess` puts one game of chess on a screen of its own (#398). Two
people can share the screen, or a person can play the computer. The scenario
holds the game, who plays each side, where everything goes on the screen and
the controls: a cursor, the piece picked up and any choice that is open. The
rules stay with `engine-chess`, which decides what is legal, and
`engine-chess-board` draws the board
([Chess board drawing](chess-board.md)). The client starts it by name
([In the client](#in-the-client)).

![A middlegame with White's knight picked up, and a check after a tap on a piece of the player not to move, on an 800×480 screen](screenshots/chess-standalone/play-800x480.png)

## The screen

The world's units are the view's pixels, with y up. The client draws text in
pixels, so the status keeps its size against the board. The board takes as
much of the view as the panel leaves it, with White at the bottom. In a view
at least 1.25 times as wide as it is tall, the panel stands at the board's
right. Otherwise it lies below the board.

| Screen | Panel | Board | Square | Text | Buttons |
| --- | --- | --- | --- | --- | --- |
| 800×480, the HyperPixel | Beside, 308 wide | 456 | 53.6 | 19.2 | 53 high |
| 1024×768, the Picade | Beside, 276 wide | 690 | 81.2 | 30.7 | 84 high |
| 480×800, the HyperPixel upright | Below | 456 | 53.6 | 19.2 | 53 high, 222 wide |

All sizes are in pixels. The text is 4% of the view's shorter side, and the
buttons are 11%.

![The same claim on the HyperPixel, the Picade and the HyperPixel upright, scaled to the same height](screenshots/chess-standalone/three-screens.png)

The panel shows up to three lines of status. Empty lines are left out, so
the lines there are stand one under another:

| Line | What it says |
| --- | --- |
| The turn or the result | White to move, Black to move, White wins, Black wins, Draw |
| What explains it | Check, Claiming a draw, Computer's turn, Checkmate, White resigned, Black resigned, Stalemate, Too few pieces, Repetition, 75-move rule, Threefold claim, 50-move claim |
| A notice, in amber | Not your piece, Can't go there, No legal moves, No claim moves, Not your turn, Game is over |
| Or what to do next | Pick a piece, Pick the move |

No line is longer than 15 letters, so that every line fits the narrowest
panel, the Picade's. That panel is 276 pixels wide. The longest line,
"Computer's turn", takes 237 pixels in Noto Sans and 250 in DejaVu Sans.

Below the status, the panel offers the actions the game allows: Claim draw,
while the player to move may claim a draw, and Resign. When nothing can be
done, as after the game ends, the panel offers neither.

The board shows its own marks: the last move, the piece picked up and the
squares it may reach, a check and the result. The screen adds these:

- **The cursor.** A blue ring lies inside the cursor's square, or around the
  action the cursor is on.
- **Choices.** While a choice is open, a veil darkens the board under it. A
  promoting pawn's four pieces stand on light squares down its file, from
  the square it reaches toward the middle of the board. The one chosen is
  pale blue. `engine-chess-board` draws them with `draw_piece`. The dialog
  that asks before a player resigns stands over the middle of the board, and
  it opens on Cancel.

![A pawn that takes on a8 offered its four pieces with the rook chosen, and the dialog that asks before White resigns](screenshots/chess-standalone/choices-800x480.png)

The client draws text over every shape, so the screen puts no text where a
shape could need to cover it. The status and the buttons' labels stay off
the board, and the dialog's question and buttons stand over the veil.

## Controls

The controls have six buttons: Up, Down, Left, Right, Confirm and Back. A
client maps its keys and controller buttons onto these and sends the buttons
held every tick. A button acts as it goes down.

- **The cursor.** A direction steps the cursor to the neighbouring square on
  the screen. Off the board's edge toward the panel, the cursor goes to the
  panel's first action, and back the other way. A direction held down steps
  again after 350 ms, then every 120 ms. A late tick takes one step, not all
  those it missed.
- **Moves.** Confirm on a piece of the player to move picks it up. Confirm
  on a square that piece may legally reach plays the move, and Confirm on
  its own square puts it down. Back puts it down too. Another piece of the
  same player takes the place of the one picked up. A square that can't be
  used changes nothing, and a notice says why for 2.5 s.
- **Promotion.** A move to the last rank offers the queen, rook, bishop and
  knight, in that order. The cursor moves along them, and Confirm chooses.
  Back, or a tap away from them, closes the choice and keeps the pawn where
  it stands.
- **Draw claims.** When a claim holds as the position stands, Claim draw
  makes it at once. When it needs the move about to be played, Claim draw
  asks for that move on the board, and it offers only moves that the claim
  could name. The claim names the move, which is not played. While a claim
  waits for its move, the button reads Cancel claim.
- **Resignation.** Resign opens the dialog. The person playing the computer
  may resign on the computer's turn too.
- **Taps.** A tap on a square or an action does what moving the cursor there
  and pressing Confirm would, so taps and buttons cannot disagree. While a
  choice is open, a tap on one of its options chooses it, and a tap anywhere
  else closes the choice. Only the press of the pointer acts.

![A draw that may be claimed now, with the cursor on Claim draw, and a claim waiting for Black's knight to name its move home](screenshots/chess-standalone/claims-800x480.png)

The controls act for a person only on that person's turn, in a game that is
still on, and only in the revision of the game they were used in. When the
game moves on, a piece picked up and a promotion's choice are dropped. After
an interruption, such as a pause, and when a new game starts, a button that
is already down acts only once it is let go. A direction held as a choice
opens or closes does not run on into it or across the board.

`ChessState::play` carries out an action chosen elsewhere, such as the
computer's move, by the same rules. `ChessState::start` puts a new or
restored game on the board with fresh controls.

## In the client

`engine-client --scenario chess` starts a game for two people at one
screen. The launcher does not offer chess until chess has its own menus
(#400).

| | Keyboard | Controller |
| --- | --- | --- |
| Move the cursor | Arrows | D-pad or left stick |
| Confirm | Enter, Space or Z | South, the bottom face button |
| Back | X or Escape | East, the right face button |
| Pause | P, or Escape with nothing to go back from | Start |

The keyboard and both controllers move the one cursor, so whoever is to
move can play with any of them. A click works as a tap does.

Escape goes back before it pauses. A step at a time, it closes a choice,
stops a claim waiting for its move or puts down a piece picked up, as Back
does. Closing a promotion's choice leaves its pawn picked up. Once there is
nothing to go back from, Escape pauses. P and Start always pause.

A pause, or the controls shown over the game, interrupts play. A button
still held when play resumes, such as the one that chose Resume, acts only
once it is let go. When the window loses focus, the client lets go of the
keys.

`spacewars-cli input press` plays as a controller would, as in
`spacewars-cli input press right` or, for the second controller,
`spacewars-cli input press south --player 2`.

## Moves in motion

A move slides across the board in 250 ms, half the time the Clock's birds
take. Only the picture slides: the game plays the move at once, and the
controls act on the position it reached. The next player may pick up a piece
and move before the slide ends, and the game comes out the same as if they
had waited. Until the move arrives, the board shows the position it left
([Moves in motion](chess-board.md#moves-in-motion)). The status already
speaks of the new position.

![Fool's mate, Black wins, and White's knight halfway to f3](screenshots/chess-standalone/ends-and-motion-800x480.png)

## The computer

The computer can play either side, or both, at Easy, Normal or Hard, the
levels of the engine's search
([The levels](../crates/engine-chess/REFERENCE.md#the-levels-and-a-players-settings)).
`Players` says who plays each side. The client still starts a game for two
people, until chess's menus offer the computer (#400).

While the computer is to move, the status says "Computer's turn", and its
search runs on a thread of its own. The computer plays what the search
chose once the search has finished and a second has passed since the move
before, or since the game began. That second, `MOVE_INTERVAL`, lets the
people at the board follow each move. A search that takes longer makes the
move later still. The interval never cuts a search short, and the search's
budget does not depend on it.

The search looks at 16,000 positions, `SEARCH_QUOTA`, for each tick of
play. A Raspberry Pi 4 searches 0.9 to 1.4 million positions a second, so a
quota is about a tick's work there. Easy's and Normal's searches end within
the first quota. Hard's million positions take 63 quotas, a little over a
second, on any machine that keeps up. A Pi 4 falls behind in its slowest
positions, and its moves come later there. The computer plays only a search
that has finished, so a slow machine plays the same moves, only later. Each
game has a seed that varies the computer's play, and each search is seeded
by it and by the number of actions the game has accepted. A game put back
on the board with its seed is played the same way again, whatever its
number.

A pause holds the search once it has taken the quotas already set going,
and the interval counts only time in play. The search works on a copy of
the game, and a turn is for one revision of it. As soon as the game moves
on, as when a person resigns or a new game takes the board, the scenario
drops the turn, and that ends its search. Leaving chess drops it the same
way. The game would refuse an action chosen for a revision it has left
behind.

During the computer's turn, the controls refuse to move its pieces, and no
draw can be claimed for it. A person playing the other side may still
resign. The dialog that asks first stays open while the computer moves, and
it closes only if that move ends the game. Two computers play each other to
the end of the game, and the board then stays as the game ended.

## Tests

The scenario's own tests cover:

- every kind of move by buttons and by taps in all three screens, each giving
  the game that playing it directly gives;
- refusals and their notices;
- claims, resignation, the computer's turn and finished games;
- the cursor's way to the panel and back, and its timing;
- buttons held through a choice, an interruption or a new game;
- the layout at five sizes;
- every line of status, the panel, the cursor's ring, the veil, the picker
  and the dialog in the frame;
- moves in motion;
- the computer's turns. Easy's and Normal's moves come as the interval ends,
  and Hard's once it has had a quota of positions for each tick. Each move
  is the one the search chooses when run directly. Two computers play to
  the end of a game. Nothing is played for a turn that a resignation, a
  host's move or a new game leaves behind. The dialog that asks before
  resigning stays open while the computer moves. The same moves come when
  nothing waits for the search. A game put back with its seed is played the
  same way under another number, and another seed plays it otherwise. Each
  action of each game has a seed of its own.

`ui_render_tests::chess` in `engine-client` draws twelve screens at 800×480,
1024×768 and 480×800. It draws them through the CPU raster and the vector
adapters, with the client's text overlay. The screens are these:

- the start;
- a middlegame with a knight picked up;
- a check, with a notice;
- a promotion for each side;
- a draw to claim now;
- a claim waiting for its move;
- the resignation dialog;
- checkmate and stalemate;
- a knight halfway across;
- the computer's turn.

The test checks three things in each capture. Nothing is drawn along the
view's edges, so no line of status runs out of its panel. The status is
written. The cursor's ring shows in its colour. The GPU scene must also plan
and tessellate each frame. The two adapters differ only where a piece's edge
falls between pixels: the CPU raster draws the pieces' cells crisp, and the
vector adapter blends their edges.

`host::chess_tests` in `engine-client` plays through the host as the
window feeds it: keys, both controllers' seats and clicks on the window.

- The keyboard, the first controller's D-pad, the second controller's stick
  and taps on each backend's frame each play en passant, castling both
  ways, a capture that promotes to a knight and a plain move. Each gives
  the game that playing the moves directly gives.
- The keys claim a draw as the position stands, a controller claims one by
  naming its move, the other resigns through the dialog, and taps resign
  as the window takes each of the three sizes.
- Escape goes back from each of the four things it closes before it
  pauses, and each opens again after the pause.
- A button held as play resumes acts only once it is let go.
- Each key and controller button gives its button. The host's keys and the
  controllers' other buttons give none.

To keep every capture, with an `index.html` that shows them, set
`SPACEWARS_CHESS_SCREEN_ARTIFACTS` to a directory:

```sh
SPACEWARS_CHESS_SCREEN_ARTIFACTS=target/chess-screen \
    cargo test -p engine-client --bin engine-client ui_render_tests::chess
```

The images on this page are vector captures, the closest the tests come to
the cabinets' GPU scene.
