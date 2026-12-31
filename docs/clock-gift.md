# Giving Someone a Clock

**Ready to wrap** means a first-time user can plug in a tested Raspberry Pi 4
or Pi 5 HyperPixel 4.0 Clock, connect it to their home Wi-Fi using only the
touchscreen and the printed card below, get the right local time, and have it
recover cleanly on its own after restarts, Wi-Fi drops, or power cuts.

Keep per-device fleet inventory, serial numbers, WireGuard peer registries
(`yocto/wireguard-peers.local.json`), and recovery keys strictly in private
notes off the repository.

## 1. Cut and Flash the Release

- [ ] **Cut, qualify, and promote a Release generation** carrying the current
  user-release baseline: persistent time zone picker (`#1280`), offline `--:--`
  setup marquee (`#1284`), kiosk Quit guard, System → Power, and watchdog
  (`#1282`), Bedtime mode (`#1283`), and WireGuard stale-handshake / DDNS
  recovery (`#1281`).
- [ ] **Confirm the recipient's setup before flashing:** destination time zone,
  a standard home Wi-Fi network (WPA2/WPA3, internet access, no captive-portal
  browser sign-in), and whether agreed remote SSH diagnostics / Clock-to-Clock
  visiting ducks over WireGuard are wanted.
- [ ] **Flash a fresh SD card** using the [flash tool](../yocto/README.md#flash)
  for HyperPixel on the Pi's own card slot:
  ```sh
  cd yocto
  npm run flash -- --boot-medium sd --profile hyperpixel --hostname <unit-name> --discard-data
  ```
  Add `--wireguard-unit <unit-id>` if enrolling the unit in your private
  [WireGuard tunnel](wireguard-tunnel.md) (first verify hub firewall isolation
  so remote units cannot reach your home LAN). Keep only agreed SSH keys and
  zero dev artifacts on `/data`.
- [ ] **Bootstrap and approve OTA on the target board + SD card:** complete
  [bootstrap](ota-bootstrap.md),
  [supervised OTA state provisioning](ota-updates.md#supervised-ota-state-provisioning),
  and [recovery approval](ota-recovery-qualification.md) for this exact board
  and SD card. Install one real signed [Release](ota-updates.md#current-implementation)
  over OTA to prove A/B promotion and rollback safety end-to-end.
- [ ] **Note board clock behavior:**
  - **Pi 5:** verify the RTC coin cell is fitted and holds time across a brief
    unplugged cold boot (`engine-os-manager status`).
  - **Pi 4:** no built-in RTC; every cold boot starts at `--:--` until NTP
    syncs over Wi-Fi ([unknown time](clock.md#unknown-time-257)).

## 2. Configure Bedroom / Gift Defaults

Set these on the Clock before starting acceptance checks (HyperPixel Clock
builds currently ship without speakers, so visual comfort matters most):

- [ ] **System → Auto-start:** set to **Clock** with a short delay (e.g., **5 s**).
- [ ] **System → Time Zone:** select the recipient's local IANA time zone and
  verify it persists across a reboot.
- [ ] **System → Performance Overlay:** **Off**; **Mute:** **On** (when no
  speakers are fitted).
- [ ] **Clock → Settings → Look → Bedtime:** choose **Dim** (warm amber
  nightlight) or **Screen off** (backlight sleep with 20 s tap-to-peek), set
  local **Starts** and **Ends** hours (e.g., **20:00** to **07:00**, or
  **8:00 PM** to **7:00 AM** if **Time** is set to 12-hour), and leave
  **Quiet nights** **On** so loud automatic events stay quiet overnight.
- [ ] **Clock → Settings → Events → How often:** **Calm** (45–75 s between
  automatic events; or **Off** if only manual events are desired).
- [ ] **System → Updates → Automatic install:** choose either **Ask first**
  (recipient taps to install when convenient) or **Automatic** with a **midday**
  local window such as **10:00–12:00** (never overnight, so an automatic update
  never wakes or lights up a dark bedroom at 3 AM).
- [ ] **Clean `/data`:** remove any test ROMs, extra saved stations, or
  personal files that do not belong on the gifted unit.

## 3. Hands-On Pre-Wrap Acceptance Checks

Run every check on the assembled case, stand, power supply, and cable that are
actually going into the box:

- [ ] **Orientation and 4-corner touch check:** open Launcher **Controls →
  Touch Test** ([touchscreen diagnostic](pi-kiosk.md#touchscreen-diagnostic))
  and confirm portrait/landscape orientation and all four corners respond
  accurately.
- [ ] **Cold offline boot and touch-only Wi-Fi setup:** forget all saved Wi-Fi
  networks and boot without Ethernet. Confirm:
  1. Auto-start launches the Clock cleanly into `--:--`.
  2. The offline setup marquee cycles helpful instructions across the face
     while time is unknown.
  3. On the touchscreen, test a wrong Wi-Fi password, let one 30-second
     **Keep this network** confirmation expire, then connect and tap **Keep
     this network** cleanly.
  4. Verify accurate local time appears against a phone across a minute change,
     and that rebooting reconnects automatically without asking again.
- [ ] **Phone-hotspot WireGuard rehearsal (if enrolled):** follow the
  phone-hotspot pre-ship rehearsal in [WireGuard tunnel](wireguard-tunnel.md)
  off your home Wi-Fi to verify external NAT traversal, remote `swadmin` SSH
  diagnostics, hub LAN isolation, and Clock-to-Clock visiting ducks, then
  forget the hotspot.
- [ ] **Bedtime mode check:** set Bedtime temporarily around the current time
  and verify warm **Dim** rendering (and, if using **Screen off**, backlight
  off → single tap wakes in warm dim for 20 s → second tap opens menu → morning
  boundary wakes cleanly to full brightness). Restore the recipient's real
  Bedtime hours afterward.
- [ ] **Safe power-off, cold power-cut, and watchdog check:** confirm the
  kiosk Launcher has no dead-end **Quit** button, test **More… → System →
  Power → Shut Down** cleanly, and verify a simulated cold power cut boots back
  straight into the Clock cleanly with no filesystem or settings loss.
- [ ] **Overnight soak:** let the Clock run overnight on the gift power supply.
  Verify zero freezes, unexpected restarts, storage errors, or unwanted
  nighttime brightness/flashes.
- [ ] **Uncoached unboxing rehearsal:** forget the test Wi-Fi via **More… →
  System → Network → Saved networks… → Forget network…**, hand someone new the
  Clock, the printed card below, and a different Wi-Fi network, and watch
  without coaching. If they hesitate at any step, tighten the card and repeat.
- [ ] **Final pack:** forget all test Wi-Fi networks, reboot once to verify the
  clean `--:--` first screen, shut down cleanly via **System → Power → Shut
  Down**, protect the screen glass, pack the tested supply, cable, stand, and
  printed card, and fill in the help contact line on the card.

---

## Printable Quick-Start Card (1 Page)

> Print from here down on a single half-sheet or full page to include in the box.

### Your Space-Wars Clock

#### 1. Plug It In & Connect to Wi-Fi

1. Plug in the supplied power adapter. After a few seconds, the Clock opens on
   its own.
2. **`--:--`** means the Clock needs Wi-Fi to set the time (it will also scroll
   short setup hints across the screen).
3. **Tap the clock face**, then tap **More… → System → Network**.  
   *(Swipe up on any list to see items lower down.)*
4. Tap your home Wi-Fi network, tap **Enter password…**, type your password,
   and tap **Connect**.
5. When asked, tap **Keep this network** within **30 seconds**.  
   *(If the timer runs out, just connect once more.)*
6. Once it says **Connection kept**, tap **Back** until you return to the Clock
   menu, then tap **Resume**. The right time appears as soon as it syncs.

After a restart or power outage, the Clock reconnects to your Wi-Fi on its own.
If `--:--` stays on screen for more than a minute, check that your Wi-Fi has
internet access or reconnect using steps 3–6.

#### 2. Everyday Things to Try

- **Open the menu:** tap anywhere on the clock face.  
  *(At night in **Screen off** Bedtime mode, tap once to wake the dim clock for
  20 seconds, and tap a second time to open the menu.)*
- **Invite a visitor:** tap **Invite… → Duck** (or Crow, Spider, or Chess).
- **Play an event right now:** tap **Events…** for rain, snow, starry night
  sky, and more.
- **Change the look & bedtime:** tap **Settings → Look** to pick **Time**
  (12/24-hour), **Theme**, **Fonts**, or adjust **Bedtime** (**Mode**: **Dim**
  or **Screen off**, **Starts** / **Ends**, and **Quiet nights**).
- **Change the time zone:** tap **More… → System → Time Zone**.
- **Restart or shut down safely:** tap **More… → System → Power**, then choose
  **Restart** or **Shut Down** and confirm. Wait a few seconds for the screen
  to stay dark before unplugging.

#### 3. Updates & Support

- **Updates:** the Clock checks for software updates on its own (see **More… →
  System → Updates**). Leave power connected while an update is installing.
- **Remote support (if enabled):** this Clock includes an optional private
  support tunnel so I can help troubleshoot or send visiting ducks between our
  Clocks — it never shares anything outside our private link.

**Need help?** Text or call: ________________________________________
