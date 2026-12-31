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
- [ ] **Inspect devices and preview before flashing a fresh SD card** using the
  [flash tool](../yocto/README.md#flash):
  ```sh
  cd yocto
  npm run flash -- --list
  npm run flash -- --dry-run --device /dev/<sd-device> --boot-medium sd --profile hyperpixel \
    --hostname <unit-name> --image <earlier-or-target-image.wic.zst> --discard-data
  ```
  - **Check the `--dry-run` output carefully before removing `--dry-run`:**
    omitting `--wireguard-unit` does **not** opt out if
    `yocto/wireguard-peers.local.json` already contains an active entry
    matching `--hostname`. Verify whether WireGuard injection is intended (or
    explicitly pass `--wireguard-unit <unit-id>` when enrolling, and verify hub
    firewall isolation first in [WireGuard tunnel](wireguard-tunnel.md)).
  - Verify the SSH keys printed in the preview match only agreed support access
    (remember the default admin key grants `swadmin` sudo access), and verify
    `--device` points to the fresh SD card rather than an existing drive.
- [ ] **Bootstrap and prove one real signed OTA install on this board + SD
  card:** complete [bootstrap](ota-bootstrap.md),
  [supervised OTA state provisioning](ota-updates.md#supervised-ota-state-provisioning),
  and [recovery approval](ota-recovery-qualification.md) for this exact board
  and SD card.
  - To prove a real signed OTA update (rather than hitting `AlreadyInstalled`
    because the flashed payload already matches the promoted Release), flash a
    compatible earlier full-disk `--image` (with its matching `.boot-id`
    sidecar and bootstrap artifacts) and install the promoted
    [Release](ota-updates.md#current-implementation) over OTA, or promote a
    subsequent distinct Release for the update step.
  - After the normal reboot, verify the new installed generation in
    `engine-os-manager status`. Rollback safety is proven separately by the
    [recovery qualification](ota-recovery-qualification.md) checklist (a
    successful normal install alone does not exercise rollback).
- [ ] **Offline startup time behavior (both Pi 4 and Pi 5):** production RTC
  capture currently does not assert cross-boot retention, so both Pi 4 and Pi 5
  Clocks start at `--:--` after a cold boot until NTP syncs over Wi-Fi
  ([unknown time](clock.md#unknown-time-257)). If you also want to verify a
  Pi 5 RTC coin cell at the hardware level, inspect the early boot capture in
  `/run/spacewars-rtc/boot.json` against a known clock using the
  [RTC qualification procedure](ota-updates.md#rtc-fallback-and-remaining-qualification).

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
  **Quiet nights** **On** so bright automatic events stay suppressed overnight.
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
  and confirm orientation and all four corners respond accurately.
- [ ] **Cold offline boot and touch-only Wi-Fi setup:** forget all saved Wi-Fi
  networks, shut down cleanly, and boot without Ethernet. Confirm:
  1. Auto-start launches the Clock cleanly into `--:--`.
  2. The offline setup marquee cycles helpful instructions across the face
     while time is unknown.
  3. On the touchscreen, test a wrong Wi-Fi password, let one 30-second
     **Keep this network** confirmation expire, then connect and tap **Keep
     this network** cleanly.
  4. Verify accurate local time appears against a phone across a minute change,
     and that rebooting reconnects automatically without asking again.
- [ ] **Unattended Wi-Fi drop recovery:** while the Clock is running normally
  with Network settings closed, power off or disconnect the test Wi-Fi access
  point briefly, then restore it. Verify the Clock keeps time smoothly and
  reconnects on its own without user intervention.
- [ ] **Phone-hotspot WireGuard rehearsal (if enrolled):** follow the
  phone-hotspot pre-ship rehearsal in [WireGuard tunnel](wireguard-tunnel.md)
  off your home Wi-Fi to verify external NAT traversal, remote `swadmin` SSH
  diagnostics, hub isolation, and Clock-to-Clock visiting ducks, then forget
  the hotspot.
- [ ] **Rejoin a temporary test network (or Ethernet) before Bedtime and
  overnight tests:** ensure the Clock has active network time synchronization
  after the hotspot exercise (when time is unknown, Bedtime intentionally stays
  awake at full brightness).
- [ ] **Bedtime mode check:** set Bedtime temporarily around the current time
  and verify warm **Dim** rendering (and, if using **Screen off**, backlight
  off → single tap wakes in warm dim for 20 s → second tap opens menu → morning
  boundary wakes cleanly to full brightness). Restore the recipient's real
  Bedtime hours afterward.
- [ ] **Safe power-off, cold power-cut, and watchdog check:** confirm the
  kiosk Launcher has no dead-end **Quit** button, verify on a normal boot that
  the kiosk watchdog is active (`systemctl show -p WatchdogUSec,StatusText spacewars-kiosk.service`),
  test **More… → System → Power → Shut Down** cleanly, and verify a simulated
  cold power cut boots straight back into the Clock with verified local time
  and no filesystem or settings loss.
- [ ] **Overnight soak:** with verified local time and the recipient's real
  Bedtime hours active, let the Clock run overnight on the gift power supply.
  Verify zero freezes, unexpected restarts, storage errors, or unwanted
  nighttime brightness/flashes.
- [ ] **Uncoached unboxing rehearsal:** remove the temporary test Wi-Fi via
  **More… → System → Network → Saved networks… → [network name] → Forget
  network… → Forget this saved profile**, confirm the saved list is empty, and
  shut down cleanly via **System → Power → Shut Down** (so previously synced
  time does not carry over). Hand someone new the boxed Clock, the printed card
  below, and a different Wi-Fi network, and watch without coaching. If they
  hesitate at any step, tighten the card and repeat.
- [ ] **Final pack:** forget all test Wi-Fi networks using the full confirmation
  path above, confirm the saved list is empty, reboot once to verify the clean
  `--:--` first screen, shut down cleanly via **System → Power → Shut Down**,
  protect the screen glass, pack the tested supply, cable, stand, and printed
  card, and fill in the help contact line on the card.

---

## Printable Quick-Start Card (1 Page — Letter or A4)

> Print from here down on a single Letter or A4 sheet (verify in print preview)
> to include in the box.

### Your Space-Wars Clock

#### 1. Plug It In & Connect to Wi-Fi

1. Plug in the supplied power adapter. After a few seconds, the Clock opens on
   its own.
2. **`--:--`** means the Clock needs Wi-Fi to set the time (it will also scroll
   short setup hints across the screen).
3. **Tap the clock face**, then tap **More… → System → Network**. Swipe up on
   any list to see items lower down.
4. Tap your home Wi-Fi network, tap **Enter password…**, type your password,
   and tap **Connect**.
5. When asked, tap **Keep this network** within **30 seconds**. If the timer
   runs out, just connect once more.
6. Once it says **Connection kept**, tap **Back** until you return to the Clock
   menu, then tap **Resume**. The right time appears as soon as it syncs.
   - *Note for nighttime setup:* if **Screen off** Bedtime mode is on and it is
     currently bedtime, the screen may turn off right after syncing. Just **tap
     once** to wake the dim clock for 20 seconds, and **tap a second time** to
     open the menu.

After a restart or power outage, the Clock reconnects to your Wi-Fi on its own.
If `--:--` stays on screen for more than a minute, check that your Wi-Fi has
internet access or reconnect using steps 3–6.

#### 2. Everyday Things to Try

- **Open the menu:** tap anywhere on the clock face (or tap once to wake, then
  tap again during **Screen off** Bedtime hours).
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
- **Remote help (if enabled):** I can connect to your Clock through a private
  link to help troubleshoot or send visiting ducks. The Clock also uses your
  internet connection to set the time and check for updates.

**Need help?** Text or call: ________________________________________
