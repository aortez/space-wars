# Standalone chess

`scenario-chess` puts one game of chess on a screen of its own (#398). Two
people can share the screen, or a person can play the computer. The scenario
holds the game, who plays each side, where everything goes on the screen and
the controls: a cursor, the piece picked up and any choice that is open. The
rules stay with `engine-chess`, which decides what is legal, and
`engine-chess-board` draws the board
([Chess board drawing](chess-board.md)). Chess's menu starts the games, for
people to play or for two computers to watch ([The menu](#the-menu)). A game
for people may be timed ([Timed games](#timed-games)). Chess keeps the last
game that people played, for them to continue later
([The kept game](#the-kept-game)). The launcher offers chess, and the client
saves the kept game ([In the client](#in-the-client)).

Two [stations](stations.md) on the same home network can also play one
another. Each has a separate board, cursor and choice of player.

![A middlegame with White's knight picked up, and a check after a tap on a piece of the player not to move, on an 800×480 screen](screenshots/chess-standalone/play-800x480.png)

## Playing another station

1. Join through **App Settings → Stations**. Press **Back** to leave the
   session connected and open **Chess** on both screens.
2. On either screen choose **New Game → Play a station**. Select the
   opponent, your colour and player, and a time control. Choose **Invite**.
3. On the other screen open **Chess invitation**. Check the opponent, your
   colour and the time control. Choose a human or a computer at Easy, Normal
   or Hard and press **Accept**. Back leaves the invitation open. Decline
   dismisses it.

Each station puts its own colour at the bottom. Both cursors move
independently. A side can play only its own moves. Each computer searches
on its own station. Two computers can play one another and the result
stays on screen until you leave the board.

**Menu** or the client's pause stops both clocks. A broken connection
stops them when Stations detects the loss. The time already spent on a
turn still counts. The other station estimates the running clock until a
move or pause reports the actual time. While disconnected, that display
holds its estimate. The two displays can differ until they reconnect.
Only the player on move can run out of time. While apart you can still
make one move in an untimed game if it's your turn. The move waits for
the other station.

**Menu → Leave board** returns to Chess's first page. **Station Game**
opens the single network save, even while the other station is away.
To continue, join again in Stations, then open **Station Game → Resume**
at both ends. If the board is already on screen, use **Menu → Reconnect**.
During play, **Waiting** means a handshake, save or acknowledgement is
pending. **Apart** means the other station is absent. If a write fails,
choose **Menu → Retry saving**.

Each station keeps one network game in `chess-station-game.json` beside
the local save. Replacing an unfinished match, an undelivered result or an
unreadable file asks for confirmation on the affected station. Back is
selected initially. **Continue Game** still holds the local game. The
[protocol and recovery notes](design/network-chess.md) explain how the two
copies catch up after a restart.

## The screen

The world's units are the view's pixels, with y up. The client draws text in
pixels, so the status keeps its size against the board. The board takes as
much of the view as the panel leaves it. Local games put White at the bottom. In a view
at least 1.25 times as wide as it is tall, the panel stands at the board's
right. Otherwise it lies below the board.

| Screen | Panel | Board | Square | Text | Buttons |
| --- | --- | --- | --- | --- | --- |
| 800×480, the HyperPixel | Beside, 308 wide | 456 | 53.6 | 19.2 | 53 high |
| 1024×768, the Picade | Beside, 276 wide | 690 | 81.2 | 30.7 | 84 high |
| 480×800, the HyperPixel upright | Below | 456 | 53.6 | 19.2 | 53 high, 144 wide |

All sizes are in pixels. The text is 4% of the view's shorter side, and the
buttons are 11%.

![The same claim on the HyperPixel, the Picade and the HyperPixel upright, scaled to the same height](screenshots/chess-standalone/three-screens.png)

The panel shows up to three lines of status. Empty lines are left out, so
the lines there are stand one under another:

| Line | What it says |
| --- | --- |
| The turn or the result | White to move, Black to move, White wins, Black wins, Draw |
| What explains it | Check, Claiming a draw, Duck's turn, Crow's turn, Computer's turn, Checkmate, White resigned, Black resigned, White timed out, Black timed out, Stalemate, Too few pieces, Repetition, 75-move rule, Threefold claim, 50-move claim, Too few to mate |
| A notice, in amber | Not your piece, Can't go there, No legal moves, No claim moves, Not your turn, Game is over |
| Or what to do next | Pick a piece, Pick the move |
| Or, as two computers show their result, when they play again | Next game in 10, down to Next game in 1 |
| Or that the kept game is not saved, in amber | Not saved |

No line is longer than 15 letters, so that every line fits the narrowest
panel, the Picade's. That panel is 276 pixels wide. The longest line,
"Computer's turn", takes 237 pixels in Noto Sans and 250 in DejaVu Sans.

Below the status, the panel offers its actions: Claim draw, while the
player to move may claim a draw, Resign, while a person plays, and Menu,
which opens chess's menu. When the game allows neither a claim nor a
resignation, as after it ends, the panel offers only Menu. Below the board,
the buttons run across the view, which may be wider than the board.

A timed game's panel also shows both clocks, Black's over White's, as
Black's side of the board is the top. Beside the board, they stand under
the status. Below the board, they stand at the right of the status's first
two lines, whose words leave room for them. Each shows its side's time on
its side's colour, in minutes and seconds, as `4:59`, and under ten seconds
in tenths too, as `0:09.5`. A pointer at its left marks the clock that
runs. An untimed game shows no clocks, and its screen is as it was.

![A timed game with Black's clock running under ten seconds, and the same game once Black's time has run out, on an 800×480 screen](screenshots/chess-standalone/clocks-800x480.png)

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
the board, and the dialog's question and buttons stand over the veil. While
the menu is open, its card is the only text, since it may reach past the
board in a square window.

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
restored game on the board with fresh controls, and closes the menu.

## The menu

Chess's menu chooses the games. Chess opens on it, and the panel's Menu
opens it over the game in play. Its page stands on a card over the middle of
the board, which a veil darkens, and the panel shows neither status nor
actions while the menu is open. The game under the menu waits: the
computer's turn takes no more time, and its search no more positions, until
the menu closes.

| Page | Rows |
| --- | --- |
| Chess | Continue Game while the kept game is unfinished and not in play, New Game, Watch Duck vs Crow, Retry saving while the kept game cannot be written, and Back to game when the menu was opened over a game |
| New Game | One player or Two players. For one player, Play as White or Black, and Computer: Easy, Normal or Hard. Then Time: Off, 3m + 2s, 5m + 3s, 10m + 5s or 15m + 10s, and Start and Back |
| Watch Duck vs Crow | Duck min, Duck max, Crow min and Crow max, each chosen from `1k`, `3k`, `10k`, `30k`, `100k`, `300k` and `1M` (default `1k`–`100k`). Then Start and Back |
| Replace saved game? | Under the title, why it asks: It is not finished, or It cannot be read. Then Replace and Back |

The menu takes the same buttons and taps as the board. Up and Down move the
cursor along the rows, and it stops at the first and the last. Confirm, or
a tap, uses the row it is on. A row that holds a choice has an arrow at
each end: Left and Right change it, round and round, and Confirm takes the
next choice. A tap takes the next choice too, or the one before on the
row's left third. Back goes back a page, to the row that opened it, and from
the first page back to the game. A tap off the card does the same. On the
menu that chess opens on, there is no game to go back to.

Start begins a new game from the standard position, played as the page
says. A new game for people may first ask before it replaces the kept game
([The kept game](#the-kept-game)). Two computers play game after game
([The computer](#the-computer)). What the pages choose lasts from one game
to the next while chess is open. Each new game takes a new number, and a
new seed for the computer's play. They are drawn in turn, as SplitMix64
draws, from the number that the scenario starts with, so the same number
draws the same games.

The menu takes the buttons over from the controls as it opens, and the
controls take them back as it closes. A button held then, such as the
Confirm that opened the menu or started a game, acts only once it is let
go. A direction held as a page shows does not run on down it.

![Chess's menu over a game, and the setup of a new game against the computer with the cursor on its level](screenshots/chess-standalone/menu-800x480.png)

## The kept game

For local play Chess keeps one game for people to come back to, the last game with a
person in it that the menu started or continued, as of its last action. A
game to watch is never kept, and leaves the kept game as it was. The
scenario keeps the game and the client saves it
([In the client](#in-the-client)). The scenario itself reads and writes
nothing.

While the kept game is unfinished and is not the game in play, the menu's
first page offers Continue Game above New Game, with the cursor on it.
Continue puts the game back as it was kept, with its players, the seed of
the computer's play and a timed game's clocks, so the computer plays on as
it would have. A finished game, won, drawn or resigned, is not offered.

A new game for people takes the kept game's place. While that game is
unfinished, or the save that the client found cannot be read, Start asks
first. The page "Replace saved game?" says why, and opens on Back, which
goes back to Start. Replace starts the new game. Over the kept game itself,
Start asks too, since the new game would replace it. Watch Duck vs Crow never
asks.

When the kept game cannot be written, the status's last line says "Not
saved" in amber, once no notice and nothing to do next needs the line. The
menu's first page then offers Retry saving, which tries the write again and
goes back to the game. Play goes on meanwhile, and each later action tries
the write again too.

## Timed games

A game for people may be timed (#401). The New Game page's Time row offers
Off, the default, then 3m + 2s, 5m + 3s, 10m + 5s and 15m + 10s: minutes
for each side, and seconds more for each of their moves, the increment.
There are no other time controls. Like the page's other choices, the row
lasts from one game to the next. A game to watch is never timed, whatever
the row says, and two computers still show their result for 10 seconds.
An untimed game plays as it always has.

Each side has a clock, the computer's included. The clocks count time in
play, the sum of the scenario's steps, 60 a second, so a change to the wall
clock neither adds nor takes time. The clock of the side to move runs while
the game is played, from its first step, so White's clock starts as the
game begins. The clocks stop while chess's menu is open, while play is
paused, while chess is left or closed, and once the game is over.

The mover's clock gains the increment as the game accepts the move, and the
other clock runs from then, while the move still slides across the board.
A claim or a resignation adds nothing, and ends the game, which stops both
clocks. The mover's clock keeps running while a promotion's choice, a claim
waiting for its move or the question before a resignation is open.

When the clock of the side to move runs out, the game ends at once, and
the rules judge the result (`Game::run_out_of_time`). The side whose time
ran out loses, and the status says "White timed out" or "Black timed out".
The game is drawn instead, "Too few to mate", when the other side could
never checkmate with what it has left. Such a side has no pawns, rooks or
queens, and has its king alone, or one knight while the side whose time ran
out has nothing but queens beside its king, or only bishops, all on squares
of one colour, while the side whose time ran out has no pawns, no knights
and no bishops on the other colour. A piece picked up is put down, and the
computer's turn ends.

The computer's turns count on its clock as a person's do. Its levels, its
search's budget and its least pace, `MOVE_INTERVAL`, are as they were, so
what it plays never depends on its clock. A turn takes a second from its
clock at Easy and Normal, and 1.05 s at Hard on a machine that keeps up
([The computer](#the-computer)). On the Picade, the slowest of 750 Hard
moves took 1.42 s ([On a Raspberry Pi 4](#on-a-raspberry-pi-4)). Every
preset adds at least 2 s a move, so the computer's clock gains on each of
its moves, and could run out only on a machine whose moves at Hard took
more than 2 s.

The kept game holds its time control and both clocks: as they stood after
each action, and as they stand when play pauses and when chess closes.
Continue resumes them, after leaving chess or a restart of the client, and
the time between counts for nobody. A client that is killed loses only the
time since the file was last written, which the player whose clock ran
keeps. A pause holds the computer's turn, which goes on as play resumes.
A turn cut short by leaving chess or by a restart begins again when the
game goes on, as it always has, so the computer's clock keeps what the cut
turn took and pays for a whole turn again.

## In the client

The launcher offers Chess after its six earlier main scenarios, without Show
all, and `engine-client --scenario chess` starts it by name. Either way,
chess opens on its menu. **App Settings → Auto-start** also offers **Chess
(Duck vs Crow)** (`chess-bots`), which launches directly into continuous Duck
vs Crow watch matches, drawing each bird's search budget from the saved
`[chess]` strength ranges and alternating who plays White after each 10-second
result hold. Duck and Crow pixel avatars stand on a wooden perch beside (or
below) the board in Watch / Auto-start matches and as the computer opponent in
1-Player games (Duck for White, Crow for Black), hopping on moves and wins.
Each time chess opens, the client draws a new number for the games that its menu starts,
whatever `--seed` says, so that the computers play other games each time,
and logs it with "opened chess on its menu". Each game put on the board
after that, by the menu or as two computers play again, is logged with
"chess put a game on the board": its number, the seed that plays it the same
way again, its players and the actions it has.

The client saves the kept game in `chess-game.json` in its config
directory, beside the settings: `$SPACEWARS_CONFIG_DIR`, or else
`~/.config/spacewars/` on Linux. It reads the file as chess opens and logs
what it found: "chess has no game kept", "chess found its game kept" with
the game's number, its actions, whether it is finished and whether it is
timed, or "chess cannot read the game it kept" with the reason. After each
update, it gives `engine-chess-save`'s slot each newer checkpoint of the
kept game. The slot's own thread writes it, so play never waits for the
disk. Each write replaces the whole file through a temporary file beside
it, so the file always holds a whole game. A file that cannot be read is
copied aside, to `chess-game.json.bad`, before a new game replaces it.

When play pauses, and as chess closes, the client waits up to a second for
the kept game to reach the disk, a timed game with its clocks as they stand
then. It logs "chess's game did not reach the disk" if the game has not.
The wait on pausing serves Restart on the pause menu, which opens chess
anew, reading the file, before the old chess closes. R restarts chess in
play the same way, and the host pauses the old chess before it opens the
new one, so its clocks reach the file first. Without a config directory,
chess plays without keeping its game.

A test or a demonstration can start from a game written by hand. In a
config directory of its own, `chess-game.json` may hold any game that the
rules allow, from any position, with a person on at least one side, as
[`engine-chess-save`](../crates/engine-chess-save/src/lib.rs) describes the
document. An untimed game's document is of version 1, and a timed game's of
version 2, with its clocks. Chess offers to continue it as it opens, with
the players, the seed and the clocks it names, and from then on keeps it as
it keeps any game. A document whose moves do not lead where it says is a
save that cannot be read.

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
does. Closing a promotion's choice leaves its pawn picked up. On the menu,
it goes back a page, and from the first page back to the game. Once there
is nothing to go back from, as on the menu that chess opens on, Escape
pauses. P and Start always pause.

A pause, or the controls shown over the game, interrupts play. A button
still held when play resumes, such as the one that chose Resume, acts only
once it is let go. When the window loses focus, the client lets go of the
keys.

`spacewars-cli input press` plays as a controller would, as in
`spacewars-cli input press right` or, for the second controller,
`spacewars-cli input press south --player 2`.

### Chess's status

While chess is open, the control socket's `status`, which
`spacewars-cli status` prints, ends with a line of its own: `chess=` and a
JSON object, as of the host's last update, paused or not. Its `version` is
1, and changes whenever a field comes to mean something else.

| Field | What it says |
| --- | --- |
| `scenario_revision`, `paused` | The host's number for this chess, and whether play is paused |
| `game`, `actions`, `seed` | The game on the board: its number, the actions it has accepted, and the seed that plays it the same way again |
| `white`, `black` | Who plays each side: `{"player": "human"}`, or `{"player": "computer", "level": "easy", "bird": "duck"}` (with optional `"strength": "10k"` for Watch / Auto-start drawn stops) |
| `position`, `side_to_move`, `move_number`, `check` | The position as FEN, the side to move, the number of the move to come, and whether the side to move is in check |
| `last_move` | The last move played, as `e2e4` or `e7e8q` |
| `search` | While the computer is to move, `thinking`, or `chosen` once its move waits only for the interval |
| `clock` | A timed game's clocks, or null for an untimed game: the time control as `base_ms` and `increment_ms`, the time each side has left as `white_ms` and `black_ms`, and `running`, the side whose clock runs, which is null once the game is over and while chess's menu is open |
| `result` | How the game ended, in the words of the Clock's chess: `{"winner": "white", "by": "checkmate"}`, with no winner for a draw. A loss on time is `timeout`, and the draw against a side that could never checkmate is `timeout-vs-insufficient-material` |
| `next_game_in_ms` | While two computers show their result, the time before they play again |
| `menu` | The menu's page while it is open: `entry`, `new-game`, `watch` or `replace` |
| `setup` | What the menu's pages have chosen: `mode`, `one-player` or `two-players`, the person's `side`, the computer's `level`, the `time`, `off` or a preset as `5+3`, and `duck_min`, `duck_max`, `crow_min`, `crow_max` for Watch Duck vs Crow |
| `kept`, `kept_on_board` | The game kept for people, `none`, `unfinished`, `finished` or `unreadable`, and whether it is the game on the board |
| `save` | The kept game's file: `off` without a config directory, `saved`, `saving` while a write is under way, or `failed` until a write succeeds |

With a network game on screen, `station` also gives the `opponent`,
`local` colour, `apart`, `paused`, `peer_paused`, `pending`, `save_failed`
and `error`. Read `side_to_move` for the turn. The additional menu pages
are `station`, `invitation`, `saved-station` and `replace-station`.

The screen shows people only what they need to play. The seed, the search
and the file are the line's alone.

### Chess's controls

While chess is played, the control socket's `ui state` lists what a tap
may reach on chess's screen as the `gameplay` screen's controls, in the
order the screen shows them. `ui activate` reaches one as a tap on it
would: the host gives chess the control's target at its next update, and
chess takes it by the path its taps take. The answer, the new `ui state`,
waits for that. Each control is named after `gameplay.chess.`:

| Where | Controls |
| --- | --- |
| The menu's rows | `continue`, `new-game`, `watch`, `retry`, `back-to-game`, `start`, `replace` and `back`, as the page shows them |
| The menu's choices | `mode`, `side`, `level`, `time`, `duck-min`, `duck-max`, `crow-min` and `crow-max`, each as `.previous` and `.next`, with the choice as their value |
| Station games | `station-new`, `station-game`, `invite`, `invitation`, `accept`, `decline`, `cancel-invite`, `resume-station`, `close-station` and `retry-station` |
| Station choices | `opponent` and `station-player` each have `.previous` and `.next`. Colour and time use `side` and `time` |
| The board | `square.a1` to `square.h8`, with the piece on the square as the value, such as `White pawn`, or `White pawn, picked up` |
| The panel | `claim-draw`, `resign` and `menu`, while the panel offers them |
| The question before a resignation | `dialog.resign` and `dialog.cancel` |
| A promotion | `promotion.queen`, `promotion.rook`, `promotion.bishop` and `promotion.knight` |

`selected_control` is the control the cursor is on. On a row that holds a
choice, it is the row as a whole, such as `gameplay.chess.level`, as it is
for the Clock's rows. A view too small for the board lists no controls.
While a promotion's choice is open, its four pieces are the only controls,
so the control API closes the choice only by choosing one. Back, or a tap
away, closes it and leaves the pawn picked up. One activation waits at a
time. It fails if play pauses before chess takes it, or after 2 seconds if
the host has not given it to chess, which then never does.

From the menu that chess opens on, with no unfinished game kept, these
start a game against the computer at Easy and play e2e4:

```sh
for control in new-game level.previous start square.e2 square.e4; do
    spacewars-cli ui activate "gameplay.chess.$control" --expect-screen gameplay
done
```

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
`Players` says who plays each side, and chess's menu chooses them.

While the computer is to move, the status says "Computer's turn", and its
search runs on a thread of its own. The computer plays what the search
chose once the search has finished and a second has passed since the move
before, or since the game began. That second, `MOVE_INTERVAL`, lets the
people at the board follow each move. A search that takes longer makes the
move later still. The interval never cuts a search short, and the search's
budget does not depend on it. In a timed game, each turn counts on the
computer's clock ([Timed games](#timed-games)).

The search looks at 16,000 positions, `SEARCH_QUOTA`, for each tick of play.
A Raspberry Pi 4 searches 0.9 to 1.4 million positions a second, so a quota
is about a tick's work there: in the client on the Picade, Hard's search was
busy for 89 to 98% of the time it took
([On a Raspberry Pi 4](#on-a-raspberry-pi-4)). Easy's and Normal's searches
end within the first quota. Hard's million positions take 63 quotas, a
little over a second, on any machine that keeps up. A Pi 4 falls behind in
its slowest positions, and its moves come later there. The computer plays
only a search that has finished, so a slow machine plays the same moves,
only later. Each game has a seed that varies the computer's play, and each
search is seeded by it and by the number of actions the game has accepted. A
game put back on the board with its seed is played the same way again,
whatever its number.

A pause, or chess's menu, holds the search once it has taken the quotas
already set going, and the interval counts only time in play. The search
works on a copy of the game, and a turn is for one revision of it. As soon
as the game moves on, as when a person resigns or a new game takes the
board, the scenario drops the turn, and that ends its search. Leaving chess
drops it the same way. The game would refuse an action chosen for a revision
it has left behind.

During the computer's turn, the controls refuse to move its pieces, and no
draw can be claimed for it. A person playing the other side may still
resign. The dialog that asks first stays open while the computer moves, and
it closes only if that move ends the game.

Two computers play each other to the end of the game, and the board then
shows its result for 10 seconds, `RESULT_HOLD`. The status's last line
counts the seconds down: "Next game in 10", then 9, down to 1. The two then
play a new game from the standard position, at the same levels, with a
number and a seed of its own, drawn as the menu draws them. Only time in
play counts toward the 10 seconds: neither a pause nor the menu does, so
nothing catches up afterwards. The people watching move no piece, and the
games between computers leave the kept game alone. A game with a person in
it stays on its result until someone acts.

## On a Raspberry Pi 4

On 2026-12-04, chess was measured in the client on the Picade,
`sw-picade-2`, a Raspberry Pi 4 with four cores, on its 1024×768 screen at
60 Hz, through the raster renderer that its kiosk runs. The client and
`spacewars-cli` were built from 5e417282 for `aarch64` by
`./update.sh --fast`, which the Picade's older image would not install. So
they ran from a scratch directory under the kiosk's service, in place of
its own client, with a config directory of their own and auto-start off.
The libraries were the older image's, which matters for the frames but not
for the search. The kiosk then went back to its own client and the Clock,
with its binaries and settings as they had been.

A script on the Picade asked for `status` every 50 ms, and noted the
client's memory and CPU time with each answer. A move was timed to within
the 70 ms or so between the samples before and after it. Chess stood on its
menu for 20 s. Two computers then played at Easy for 150 s, at Normal for
150 s and at Hard for 14 minutes, through five games to their ends and the
start of a sixth. Another script followed Hard's search threads for a
minute, and `status` was then asked for every 5 s only, for two minutes.
Five times each, during Hard's search, play was paused, chess was left for
the launcher from the pause menu, and the menu started a new game to watch.
Last, a client started afresh watched each level in turn, for the memory
that each takes.

| | Easy | Normal | Hard |
| --- | --- | --- | --- |
| Moves timed | 140 | 140 | 750 |
| From one move to the next, median | 1.000 s | 1.000 s | 1.050 s |
| The longest | 1.038 s | 1.049 s | 1.417 s |
| Moves more than 1.15 s apart | none | none | 15 |
| The client's CPU, of one core | 32% | 34% | 100 to 120% |
| Two-second spans with a frame over 25 ms | 2 of 75 | 2 of 75 | 3 of 417 |
| The slowest update in a span, median | 0.4 ms | 0.8 ms | 8.3 to 8.7 ms |

- **The search.** The 56 of Hard's searches followed each lived 1.01 to
  1.04 s, and ran for 0.91 to 1.01 s of it, 89 to 98%. A quota is about a
  tick's work on a Pi 4, as `SEARCH_QUOTA` means it to be, and Hard moves
  every 63 quotas, 1.05 s, while the Pi 4 keeps up. Fourteen of the fifteen
  slow moves came one after another, in one game's attack on a king with
  both queens on the board, where the Pi 4 did not keep up.
- **Memory.** A fresh client held 49 MiB on chess's menu, and 49 and 51 MiB
  after games at Easy and at Normal. Hard's 16 MiB tables took it to 61 to
  67 MiB in its first 90 s of Hard against Hard. A client that had played
  Hard for longer held 82 MiB, and stayed there through the 22 minutes of
  games at every level that followed.
- **Frames.** The client drew 60 frames a second at every level. A frame
  that took two refreshes was as rare at Hard as at Easy, and with `status`
  asked for every 5 s only, none of the 24 spans sampled had one. Each of
  Hard's turns begins on the UI thread by making its 16 MiB table, which
  clears whatever memory it reuses, 4 to 8 ms on a Pi 4 by
  [the engine's measurements](../crates/engine-chess/REFERENCE.md#the-levels-and-a-players-settings).
  The slowest update of each span was 8 to 12 ms at Hard, which fits in a
  frame's 16.7 ms.
- **Interruptions.** The times run from the start of `spacewars-cli`, so
  they include its own start and the client's turn to read the socket. A
  pause held the search within 87 to 97 ms, before its answer came at 113
  to 137 ms. Leaving for the launcher from the pause menu ended the
  search's thread within 19 to 58 ms, and the launcher showed within 66 to
  104 ms. A new game to watch, by Menu, Watch Computers and Start, held the
  old search within 30 to 84 ms, as the menu opened, and its thread was
  gone within 239 to 265 ms, as Start took the board.

The budgets stay as they were. Easy and Normal keep `MOVE_INTERVAL`, as near
as the samples tell. A smaller `SEARCH_QUOTA` would slow Hard on every
machine, and a larger one would leave a Pi 4 further behind. Hard's table
costs the Picade no frames, so it is still made as each turn begins.

Not measured: the Pi 5 with the HyperPixel, `spacewars`, which was offline.
What [the engine's reference](../crates/engine-chess/REFERENCE.md#on-the-kiosks)
says of the Pi 5 was measured outside the client. Nor was the vector
renderer measured on a kiosk, nor 800×480 or 480×800 on a kiosk. The run's
records stay on the workstation, under
`target/chess-benchmarks/picade-400-20261204/`.

## Tests

The [Stations tests](stations.md#checks) include two graphical clients
playing on loopback. Run just the Chess pairings under Xvfb with

```sh
xvfb-run -a cargo test --locked -p engine-client --test ui_control_functional -- --ignored stations::chess_ --test-threads=1
```

The scenario's own tests cover:

- every kind of move by buttons and by taps in all three screens, each giving
  the game that playing it directly gives;
- refusals and their notices;
- claims, resignation, the computer's turn and finished games;
- the cursor's way to the panel and back, and its timing;
- buttons held through a choice, an interruption or a new game;
- reaching each target that each kind of screen shows, in all three
  screens, as the control API does, which does what a tap on the target
  does; the targets each screen shows, the one the cursor is on, the
  actions that carry them, and targets off the screen doing nothing;
- the menu: each page and its rows, choices by buttons and by taps, Back and
  taps off the card, the game waiting under the menu, the choices kept from
  one game to the next, the number and seed of each game it starts, buttons
  held as it opens and closes, and the buttons handed over as a tap opens or
  closes it, after an interruption too;
- the kept game: each action of a game for people kept as it is played, and
  nothing of a game to watch or of the computers' next game; Continue
  putting a saved game back as it was, with the computer answering as it
  would have; a finished game neither offered nor asked about; the question
  before a new game replaces an unfinished game or a save that cannot be
  read, for its own reason; and Retry saving, offered only while a write has
  failed;
- timed games: only the clock of the side to move runs, from the game's
  start; the increment as the game accepts a move, by the controls or the
  computer; the clocks stopped under the menu and once the game is over; a
  loss on time, which puts down a piece picked up, and the draw against a
  lone king; the computer's clock gaining on each of six moves at Hard and
  3m + 2s; the Time row, with games to watch never timed; a timed game kept
  with its clocks, and Continue; and what a clock shows;
- the layout at five sizes, with the menu's card and a timed game's clocks;
- every line of status, with Not saved after a notice and what to do next,
  and the countdown to two computers' next game, rounded up, the panel, the
  cursor's ring, the veil, the picker, the dialog and the menu's card in the
  frame, and the words of every title, line and row of the menu, each
  fitting its card;
- moves in motion;
- the computer's turns. Easy's and Normal's moves come as the interval ends,
  and Hard's once it has had a quota of positions for each tick. Each move
  is the one the search chooses when run directly. Two computers play to
  the end of a game. Nothing is played for a turn that a resignation, a
  host's move or a new game leaves behind. The dialog that asks before
  resigning stays open while the computer moves. The same moves come when
  nothing waits for the search. A game put back with its seed is played the
  same way under another number, and another seed plays it otherwise. Each
  action of each game has a seed of its own. Two computers show their
  result for 10 seconds, which neither the menu nor the people watching
  move on, then play a new game from the standard position at the same
  levels, with a number and a seed of its own. A game with a person in it
  stays as it ended.

`ui_render_tests::chess` in `engine-client` draws twenty-two screens at
800×480, 1024×768 and 480×800. It draws them through the CPU raster and the vector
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
- the computer's turn;
- a timed game with Black's clock running, and the same game once Black's
  time has run out;
- the menu as chess opens on it, the setup of a new game, the setup of a
  game to watch, and the menu over a game,
- station setup, an invitation, confirmation before replacing the station
  game and Black's view of a timed match.

The test checks three things in each capture. Nothing is drawn along the
view's edges, so no line of status runs out of its panel. The status, or
the menu's title, is written. The cursor's ring shows in its colour, around
the menu's row it is on while the menu is open. In the timed screens, it
also checks each clock's ground and time, and the pointer at the clock that
runs. The GPU scene must also plan and tessellate each frame. The two
adapters differ only where a piece's edge falls between pixels: the CPU
raster draws the pieces' cells crisp, and the vector adapter blends their
edges.

`host::chess_tests` in `engine-client` plays through the host as the
window feeds it: keys, both controllers' seats, clicks on the window and
the control API's activations.

- The keyboard, the first controller's D-pad, the second controller's
  stick, taps on each backend's frame and the control API each play en
  passant, castling both ways, a capture that promotes to a knight and a
  plain move. Each gives the game that playing the moves directly gives.
- The keys claim a draw as the position stands, a controller claims one by
  naming its move, the other resigns through the dialog, and taps resign
  as the window takes each of the three sizes. The control API claims by
  naming a move, and resigns after cancelling once.
- The keyboard, the first controller's D-pad, the second controller's
  stick, taps and the control API each set up a game on the menu in each
  of the three sizes: one player as Black against Hard, two computers at
  Easy and Hard, two players, one player against Easy, and two computers
  at Hard and Easy. Each then opens the menu from the panel and goes back
  to its game. A person plays the computer through the menu.
- Chess's controls for the control API on each kind of screen: their
  names, labels and values, a piece picked up and put down, the one the
  cursor is on, and each naming one target. An activation waits for the host's next update, one at a time;
  a pause, another request or chess closing drops it.
- Escape goes back from each of the six things it closes, the menu and its
  pages among them, before it pauses, and each opens again after the pause.
  On the menu that chess opens on, Escape pauses at once.
- A button held as play resumes acts only once it is let go.
- Each key and controller button gives its button. The host's keys and the
  controllers' other buttons give none.
- Chess keeps its game in a directory of its own. A person's game against
  the computer, left on the computer's reply, is in the file as chess
  closes. Chess opens on it again, as after a restart, and offers to
  continue it. Two computers play a game in between, and the file stays as
  it was. Continue puts the game back with its players and seed, and once
  the person resigns, it is offered no more.
- A game that cannot be written says Not saved, and play goes on, until
  Retry saving writes it.
- A timed game's clocks reach the file as play pauses, once, and stand
  still through the pause. Restart from the pause menu and R in play each
  open chess anew on the clocks as they stood, and Continue resumes them.
  Closing chess writes them as they stand.
- A pause, however long, stops the time before two computers play again.
- Chess's line of `status`, whole as chess opens, then through the menu's
  pages and choices, a game against the computer while its search thinks
  and chooses, a resignation, a check, a stalemate, and two computers'
  checkmate with the time before they play again. The file's state follows
  a failed write and the retry that succeeds. A timed game's line gives its
  clocks and the Time row's choice, and names a loss on time and the draw.

`host::pizza_tests` checks that the host gives chess's activations to
chess alone. `ipc::chess` checks the control socket's side: `ui state`
lists chess's controls, and `ui activate` answers once the host has given
chess the control, or fails when chess did not take it, when it waited too
long, or while another activation waits.

`ui_control_functional`'s `chess` smoke test, which runs on every pull
request, drives a real client through the control socket alone. It starts
chess from the launcher, sets up a game against the computer at Easy on the
menu, plays e2e4 by its squares and waits for the computer's answer. It
then resigns through the dialog, and finds chess's controls gone once play
pauses.

To keep every capture, with an `index.html` that shows them, set
`SPACEWARS_CHESS_SCREEN_ARTIFACTS` to a directory:

```sh
SPACEWARS_CHESS_SCREEN_ARTIFACTS=target/chess-screen \
    cargo test -p engine-client --bin engine-client ui_render_tests::chess
```

The images on this page are vector captures, the closest the tests come to
the cabinets' GPU scene, but for the two under
[Qualification](#qualification), which real clients took.

## Qualification

On 2026-12-04, scripts outside the repository played chess in real clients
built from 5e417282 with `--profile ci`, on the workstation under Xvfb, each
in a window set to its size. Keys went in through the X server's test
extension, as a keyboard's do, a controller's buttons through
`spacewars-cli input press`, taps as clicks on the window, and the control
API's activations through `spacewars-cli ui activate`. The scripts read what
came of them from `status`, `ui state` and the kept game's file. Chess draws
new games each time it opens, whatever the client's seed, so the reports
name the number and seed of each game that the computer played to its end.
All 134 checks passed.

- **Every route, both renderers, three sizes.** At 800×480, 1024×768 and
  480×800, through the raster and the vector renderer, the menu set up a
  game for two people. Each of the four routes, taps, the control API, keys
  and a controller, picked up a piece and put it down, and played two moves
  of a line to a promotion. Another route then closed the promotion's
  choice, which kept the pawn picked up, and promoted it. The control API
  promoted at once, since it offers only the four pieces while the choice is
  open. Another route opened the menu over the game and went back to it, and
  another cancelled a resignation and then resigned. Over the six runs, each
  route set up the game, promoted, opened the menu and resigned at least
  once, and the pawn became each of the four pieces.
- **Each mode to its end.** In an 800×480 window, a person played each side
  against each level, by the four routes in turn, choosing each move as
  Normal would, to checkmate in 41 to 209 half-moves. Each game stayed on
  its result, kept as finished. Two people played to fool's mate and to a
  stalemate, and each route claimed a draw by repetition: two as the
  position stood, and two by naming the knight's move home after cancelling
  a claim. Two computers at Easy played two games to their results and began
  a third, each new game at the same levels with a seed of its own. A pause
  stopped the countdown to the next game, and neither a tap on the board nor
  the control API's activation picked up a piece.
- **The kept game.** A person's game against Normal was kept through the
  Clock, through two games between computers, and through a restart of the
  client. Each time, chess offered Continue first and put the game back as
  it was, under a new number with the same seed. With the config directory
  made read-only, a write failed, `status` said so and play went on. The
  menu then offered Retry saving, which wrote the game once the directory
  could be written again. Start asked before replacing the game, on Back,
  which left it as it was, and Replace put the new game in the file. A game
  that the person resigned was kept as finished, and chess offered it
  neither after leaving nor after a restart.
- **Interruptions.** In 45 rounds against Hard, five of each kind, the
  script paused during the search and just after a move, and opened the menu
  during the search. It started a new game over the search, and from the
  menu as the computer's move began to slide. It restarted chess with R and
  left for the launcher during the search, and it killed the client just
  after a move, then continued the game in a new one. Two computers at Hard
  were interrupted three times in each of their rounds, by a pause, the menu
  or R. All the while, another thread read `status` every 25 ms and the kept
  game's file every 10 ms. Each move shown was one step by the side to move,
  every move of the person's side was one the script played, and every write
  of the file could be read. The file never went back to a game it had left,
  nor lost a move it had written, and each game continued after a kill was
  the game in the file.
- **Launching.** `--scenario chess`, `--scenario clock` and the hidden
  `--scenario null` each started their scenario at once. The launcher's main
  list was Clock, Space-Wars, Scorched Earth, Pizza, Falling, NES Library
  and Chess. Auto-start offered Off, Clock, Spacewars bots and Clock
  training, and with its delay at 5 s it still started the Clock from the
  launcher after 5 s. A game written by hand, from a position of its own
  with a pawn about to promote, was offered, continued and kept as it went
  on.

![A promotion's choice in a real client at 800×480, 1024×768 and 480×800, through the raster renderer above and the vector renderer below, scaled to the same height](screenshots/chess-standalone/two-renderers.png)

The records and the scripts stay on the workstation, under
`target/chess-benchmarks/workstation-400-20261204/` and
`target/chess-benchmarks/tools-400-20261204/`.

### Timed games

On 2026-12-05, for #401, scripts of the same kind played timed chess in
real clients built with `--profile ci` from 4114a688, the last commit of
#868, which main took unchanged as e4726302. They ran on the workstation
under Xvfb. Of 251 checks, 250 passed.
The one that failed expected Black's clock to stand still just after the
computer's first move. The clock had rightly run for a moment, and that
session passed in full when run again with the expectation corrected.

- **Every route, both renderers, three sizes.** At 800×480, 1024×768 and
  480×800, through the raster and the vector renderer, one route set up
  games for two people on the menu, each route at least once. An untimed
  game showed no clocks, `status` gave it none, and its file was of
  version 1. The route turned the Time row through each preset, round to
  Off and back, and started a game at one of them, each preset at least
  once. White's clock ran from the start. Taps, the control API, keys and
  a controller each played a move for each side, and each of the 48 moves
  gave the mover the preset's increment as it was played, less the 0 to
  117 ms between reading the clock and playing the move. Both clocks
  showed on their grounds, with the pointer at the one that ran. A pause
  and chess's menu each stopped both clocks, which ran again after, and
  the pause wrote them to the file as they stood. Last, each session
  continued a timed game written by hand, with 12 s left for the side to
  move. Its clock showed tenths for its last ten seconds, and it lost on
  time, or drew where the other side had too little to mate, as the file
  then said.
- **A whole preset.** A controller set up a game as Black against Easy at
  3m + 2s. The computer moved and the person never did, and Black's three
  minutes ran out in 180 s of real time, both times the session ran: a
  loss on time.
- **The computer's clock.** A person played the computer at each level and
  each preset, as White and as Black in turn, choosing each move at once
  as Normal would, to the game's end or to 40 of the computer's moves. Of
  the computer's 385 moves, each took 1.000 to 1.001 s from its clock at
  Easy and Normal, and 1.000 to 1.051 s at Hard. Its clock gained on every
  move, and never ran out. Easy lost its four games, Normal won one and
  Hard two, and five reached 40 moves unfinished.
- **The kept game.** A person's game against Normal at 5m + 3s kept its
  clocks through a pause, a visit to the Clock, chess's menu, R in play, a
  restart of the client and a kill. Continue resumed the clocks as they
  stood each time, but for the kill, after which the person had back the
  3 s since the last write. A computer's turn cut short by leaving began
  again on Continue, and took a whole second from its clock as it stood.
- **R in play.** A first probe found that R, which restarts chess without
  the pause menu, brought a timed game back with its clocks as of its last
  action, as the host opened the new chess before the old one wrote its
  clocks. #868 fixed that before it merged, and the run above is of the
  fixed client.

No device was measured again: the clocks add no search work, and the
computer's pace on a Pi 4 is above
([On a Raspberry Pi 4](#on-a-raspberry-pi-4)). The Pi 5 was left out, as
it was for #400.

![A timed game's last ten seconds in real clients at 800×480, 1024×768 and 480×800, through the raster renderer above and the vector renderer below, scaled to the same height](screenshots/chess-standalone/clocks-two-renderers.png)

The records and the scripts stay on the workstation, under
`target/chess-benchmarks/workstation-401-20261205/` and
`target/chess-benchmarks/tools-401-20261205/`.
