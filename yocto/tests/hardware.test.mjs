import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { assertBootCompatibility, bootMediumCommandLine, deviceProfileText, PICADE_PI5_LINES, readBootIdentity, setBootMedium, setHardwareProfile, validateBootMedium, validateProfile } from '../scripts/hardware.mjs';
import { defaultBuildDir, defaultImageDir, MACHINE, preferredImages, YOCTO_DIR } from '../scripts/paths.mjs';

const hardwareFiles = join(YOCTO_DIR, 'meta-spacewars/recipes-spacewars/spacewars-hardware/files');

function fixture(t, profile) {
  const root = mkdtempSync(join(tmpdir(), 'spacewars-hardware-test-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const boot = join(root, 'boot');
  const sys = join(root, 'sys');
  const run = join(root, 'run');
  mkdirSync(boot);
  mkdirSync(sys);
  mkdirSync(join(sys, 'firmware/devicetree/base'), { recursive: true });
  writeFileSync(join(sys, 'firmware/devicetree/base/model'), 'Raspberry Pi 4 Model B Rev 1.5\0');
  if (profile) writeFileSync(join(boot, 'spacewars-device.txt'), deviceProfileText(profile));
  return {
    root, boot, sys, run,
    launch() {
      return spawnSync('sh', [join(hardwareFiles, 'spacewars-hardware.sh')], {
        encoding: 'utf8',
        env: { ...process.env, SPACEWARS_BOOT_DIR: boot, SPACEWARS_SYS_DIR: sys, SPACEWARS_HARDWARE_RUN_DIR: run },
      });
    },
    environment() { return readFileSync(join(run, 'hardware.env'), 'utf8'); },
  };
}

test('build and artifact paths isolate the unified machine from older checkouts', () => {
  assert.match(readFileSync(join(YOCTO_DIR, 'kas-spacewars.yml'), 'utf8'), new RegExp(`machine: ${MACHINE}\\n`));
  if (!process.env.KAS_BUILD_DIR) assert.ok(defaultBuildDir().endsWith(`-yocto-build-${MACHINE}${process.env.SPACEWARS_GPU === '0' ? '' : '-gpu'}`));
  assert.equal(defaultImageDir(), join(defaultBuildDir(), 'tmp/deploy/images', MACHINE));
  assert.equal(preferredImages('wic.gz')[0], `spacewars-image-${MACHINE}.rootfs.wic.gz`);
});

test('only explicit known hardware profiles can be flashed', () => {
  for (const name of ['hdmi', 'picade', 'hyperpixel']) {
    assert.equal(validateProfile(name), name);
    assert.ok(deviceProfileText(name).includes(`include spacewars-profiles/${name}.txt`));
    // Only a Picade card carries the HAT's Pi 5 lines, which a Pi 4 skips.
    assert.equal(deviceProfileText(name).endsWith(`[all]\n${PICADE_PI5_LINES}`), name === 'picade');
    assert.equal(deviceProfileText(name).includes('[pi5]'), name === 'picade');
  }
  for (const name of [null, '', 'pi4', '../picade', 'picade\ninclude other.txt']) {
    assert.throws(() => validateProfile(name), /Select --profile/);
  }
});

function privateBootMount({ missingProfile = false, identity = 'a'.repeat(64), denyRead = false, corruptReadback = false } = {}) {
  let mountPoint;
  let selected;
  let unmounted = false;
  let ordinaryReaderDenied = false;
  const run = (program, args, options = {}) => {
    assert.equal(program, 'sudo');
    const [command, ...rest] = args;
    if (command === 'mount') {
      mountPoint = rest.at(-1);
      mkdirSync(join(mountPoint, 'spacewars-profiles'));
      if (!missingProfile) writeFileSync(join(mountPoint, 'spacewars-profiles/hyperpixel.txt'), 'profile fixture\n');
      writeFileSync(join(mountPoint, 'spacewars-boot-id'), identity + '\n');
      // Model a root-owned FAT mount hidden by umask 077. Only the sudo runner
      // can enter it; tests retain ownership solely to clean up the fixture.
      chmodSync(mountPoint, 0);
      ordinaryReaderDenied = !existsSync(join(mountPoint, 'spacewars-boot-id'));
      return '';
    }
    if (command === 'umount') {
      chmodSync(mountPoint, 0o700);
      rmSync(join(mountPoint, 'spacewars-profiles'), { recursive: true });
      rmSync(join(mountPoint, 'spacewars-boot-id'));
      if (existsSync(join(mountPoint, 'spacewars-device.txt'))) rmSync(join(mountPoint, 'spacewars-device.txt'));
      unmounted = true;
      return '';
    }
    if (denyRead && (command === '/bin/sh' || command === 'cat')) throw new Error('sudo read denied');
    chmodSync(mountPoint, 0o700);
    try {
      if (command === 'tee') selected = options.input;
      if (corruptReadback && command === 'cat' && rest.at(-1).endsWith('/spacewars-device.txt')) return 'wrong profile\n';
      return execFileSync(command, rest, options);
    } finally {
      chmodSync(mountPoint, 0);
    }
  };
  return { run, result: () => ({ selected, unmounted, ordinaryReaderDenied, removed: !existsSync(mountPoint) }) };
}

const flashUtils = { getPartitionDevice: () => '/dev/fixture1', success() {}, info() {} };

test('flash profile selection can inspect a private root-managed boot mount', { skip: process.getuid() === 0 }, () => {
  const fixture = privateBootMount();
  setHardwareProfile(flashUtils, '/dev/fixture', 'hyperpixel', 'a'.repeat(64), false, fixture);
  assert.deepEqual(fixture.result(), {
    selected: deviceProfileText('hyperpixel'), unmounted: true, ordinaryReaderDenied: true, removed: true,
  });
});

test('profile failures preserve the selection and always unmount the boot filesystem', () => {
  for (const options of [{ missingProfile: true }, { identity: 'b'.repeat(64) }, { denyRead: true }]) {
    const fixture = privateBootMount(options);
    assert.throws(() => setHardwareProfile(flashUtils, '/dev/fixture', 'hyperpixel', 'a'.repeat(64), false, fixture));
    const result = fixture.result();
    assert.equal(result.selected, undefined);
    assert.ok(result.unmounted && result.removed);
  }
});

test('profile selection verifies the bytes read back after writing', () => {
  const fixture = privateBootMount({ corruptReadback: true });
  assert.throws(() => setHardwareProfile(flashUtils, '/dev/fixture', 'hyperpixel', 'a'.repeat(64), false, fixture), /readback/);
  assert.ok(fixture.result().unmounted && fixture.result().removed);
});

// The fresh default from the image's boot partition, including its double space.
const FRESH_COMMAND_LINE = 'dwc_otg.lpm_enable=0 root=/dev/sda2 rootfstype=ext4 rootwait  net.ifnames=0 console=tty1 fbcon=map:01 roottimeout=30\n';
const SD_COMMAND_LINE = FRESH_COMMAND_LINE.replace('root=/dev/sda2', 'root=/dev/mmcblk0p2');

test('only explicit known boot media can be flashed', () => {
  for (const name of ['usb', 'sd']) assert.equal(validateBootMedium(name), name);
  for (const name of [null, '', 'mmc', 'SD', 'sd\n', 'toString']) {
    assert.throws(() => validateBootMedium(name), /Select --boot-medium/);
  }
});

test('SD flashing changes only the fresh default root', () => {
  assert.equal(bootMediumCommandLine(FRESH_COMMAND_LINE, 'sd'), SD_COMMAND_LINE);
  assert.equal(bootMediumCommandLine(FRESH_COMMAND_LINE, 'usb'), FRESH_COMMAND_LINE);
  for (const text of [
    FRESH_COMMAND_LINE.replace('root=/dev/sda2', 'root=PARTUUID=076c4a2a-02'),
    FRESH_COMMAND_LINE.replace('root=/dev/sda2', 'root=/dev/sda3'),
    SD_COMMAND_LINE,
    FRESH_COMMAND_LINE.replace('rootwait', 'rootwait root=/dev/sda2'),
    FRESH_COMMAND_LINE.trimEnd(),
    FRESH_COMMAND_LINE + FRESH_COMMAND_LINE,
  ]) {
    assert.throws(() => bootMediumCommandLine(text, 'sd'), /fresh image default/);
  }
});

function commandLineMount(initial, { corruptReadback = false } = {}) {
  let mountPoint;
  let written;
  let unmounted = false;
  const run = (program, args, options = {}) => {
    assert.equal(program, 'sudo');
    const [command, ...rest] = args;
    if (command === 'mount') {
      mountPoint = rest.at(-1);
      writeFileSync(join(mountPoint, 'cmdline.txt'), initial);
      return '';
    }
    if (command === 'umount') {
      rmSync(join(mountPoint, 'cmdline.txt'));
      unmounted = true;
      return '';
    }
    if (command === 'tee') written = options.input;
    if (corruptReadback && command === 'cat' && written !== undefined) return initial;
    return execFileSync(command, rest, options);
  };
  return { run, result: () => ({ written, unmounted, removed: !mountPoint || !existsSync(mountPoint) }) };
}

test('SD root selection reads back its write and always unmounts the boot filesystem', () => {
  const sd = commandLineMount(FRESH_COMMAND_LINE);
  setBootMedium(flashUtils, '/dev/fixture', 'sd', false, sd);
  assert.deepEqual(sd.result(), { written: SD_COMMAND_LINE, unmounted: true, removed: true });
  const usb = commandLineMount(FRESH_COMMAND_LINE);
  setBootMedium(flashUtils, '/dev/fixture', 'usb', false, usb);
  assert.deepEqual(usb.result(), { written: undefined, unmounted: false, removed: true });
  const provisioned = commandLineMount(FRESH_COMMAND_LINE.replace('root=/dev/sda2', 'root=PARTUUID=076c4a2a-02'));
  assert.throws(() => setBootMedium(flashUtils, '/dev/fixture', 'sd', false, provisioned), /fresh image default/);
  assert.deepEqual(provisioned.result(), { written: undefined, unmounted: true, removed: true });
  const corrupt = commandLineMount(FRESH_COMMAND_LINE, { corruptReadback: true });
  assert.throws(() => setBootMedium(flashUtils, '/dev/fixture', 'sd', false, corrupt), /readback/);
  assert.ok(corrupt.result().unmounted && corrupt.result().removed);
});

test('HDMI selection uses the connected connector, not the first DRM card', t => {
  const f = fixture(t, 'hdmi');
  for (const [name, status] of [['card1-HDMI-A-1', 'disconnected'], ['card1-HDMI-A-2', 'connected']]) {
    const connector = join(f.sys, 'class/drm', name);
    mkdirSync(connector, { recursive: true });
    writeFileSync(join(connector, 'status'), `${status}\n`);
  }
  const result = f.launch();
  assert.equal(result.status, 0, result.stderr);
  assert.match(f.environment(), /SLINT_DRM_OUTPUT=HDMI-A-2\n/);
  assert.match(f.environment(), /SLINT_KMS_ROTATION=0\n/);
  assert.match(f.environment(), /ALSA_CARD=vc4hdmi1\n/);
  assert.doesNotMatch(f.environment(), /DPI-1/);
});

test('missing HDMI detection leaves output selection to Slint', t => {
  const f = fixture(t, 'hdmi');
  assert.equal(f.launch().status, 0);
  assert.doesNotMatch(f.environment(), /SLINT_DRM_OUTPUT|ALSA_CARD/);
});

test('Picade routes audio to the HAT without touching backlight files', t => {
  const f = fixture(t, 'picade');
  const backlight = join(f.sys, 'class/backlight/backlight');
  mkdirSync(backlight, { recursive: true });
  writeFileSync(join(backlight, 'bl_power'), '4\n');
  assert.equal(f.launch().status, 0);
  assert.match(f.environment(), /ALSA_CARD=sndrpihifiberry\n/);
  assert.equal(readFileSync(join(backlight, 'bl_power'), 'utf8'), '4\n');
});

test('HyperPixel retains its existing rotation, USB audio and backlight workaround', t => {
  const f = fixture(t, 'hyperpixel');
  const backlight = join(f.sys, 'class/backlight/backlight');
  mkdirSync(backlight, { recursive: true });
  writeFileSync(join(backlight, 'bl_power'), '4\n');
  writeFileSync(join(backlight, 'brightness'), '0\n');
  assert.equal(f.launch().status, 0);
  assert.match(f.environment(), /SLINT_DRM_OUTPUT=DPI-1\nSLINT_KMS_ROTATION=90\nALSA_CARD=Audio\n/);
  assert.equal(readFileSync(join(backlight, 'bl_power'), 'utf8'), '0\n');
  assert.equal(readFileSync(join(backlight, 'brightness'), 'utf8'), '1\n');
});

test('a Picade card starts on a Pi 5 with its HAT lines and routes audio to the HAT', t => {
  const f = fixture(t, 'picade');
  writeFileSync(join(f.sys, 'firmware/devicetree/base/model'), 'Raspberry Pi 5 Model B Rev 1.1\0');
  const result = f.launch();
  assert.equal(result.status, 0, result.stderr);
  assert.match(f.environment(), /SPACEWARS_HARDWARE_PROFILE=picade\n/);
  assert.match(f.environment(), /ALSA_CARD=sndrpihifiberry\n/);
});

test('Picade refuses unsupported boards instead of silently starting without its HAT', t => {
  const f = fixture(t, 'picade');
  writeFileSync(join(f.sys, 'firmware/devicetree/base/model'), 'Raspberry Pi 5 Model B Rev 1.0\0');
  writeFileSync(join(f.boot, 'spacewars-device.txt'), '[all]\ninclude spacewars-profiles/picade.txt\n[all]\n');
  let result = f.launch();
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /needs the Pi 5 lines/);
  writeFileSync(join(f.sys, 'firmware/devicetree/base/model'), 'Raspberry Pi 3 Model B Rev 1.2\0');
  writeFileSync(join(f.boot, 'spacewars-device.txt'), deviceProfileText('picade'));
  result = f.launch();
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /supports Pi 4 and Pi 5 Model B/);
});

test('missing, invalid and ambiguous selections fail without executing boot-file content', t => {
  const f = fixture(t);
  assert.notEqual(f.launch().status, 0);
  writeFileSync(join(f.boot, 'spacewars-device.txt'), 'include spacewars-profiles/unknown.txt\n');
  assert.notEqual(f.launch().status, 0);
  writeFileSync(join(f.boot, 'spacewars-device.txt'), deviceProfileText('hdmi') + deviceProfileText('picade'));
  assert.notEqual(f.launch().status, 0);
  writeFileSync(join(f.boot, 'spacewars-device.txt'), 'exit 99\n' + deviceProfileText('hdmi'));
  assert.equal(f.launch().status, 1);
  writeFileSync(join(f.boot, 'spacewars-device.txt'), '[pi4]\ninclude spacewars-profiles/hdmi.txt\n');
  assert.equal(f.launch().status, 1);
  // The Pi 5 lines are accepted only verbatim, last, and after a Picade include.
  for (const selection of [
    deviceProfileText('hdmi') + PICADE_PI5_LINES,
    PICADE_PI5_LINES + deviceProfileText('hdmi'),
    deviceProfileText('picade') + PICADE_PI5_LINES,
    deviceProfileText('picade') + 'dtparam=audio=off\n',
    deviceProfileText('picade').replace('button5=310', 'button5=311'),
    deviceProfileText('picade').replace('dtoverlay=picade,noactled\n', ''),
    deviceProfileText('picade').replace(/\[all\]\n$/, ''),
  ]) {
    writeFileSync(join(f.boot, 'spacewars-device.txt'), selection);
    assert.equal(f.launch().status, 1, selection);
  }
});

test('Windows line endings are accepted in boot profile selection', t => {
  const f = fixture(t, 'picade');
  writeFileSync(join(f.boot, 'spacewars-device.txt'), deviceProfileText('picade').replaceAll('\n', '\r\n'));
  assert.equal(f.launch().status, 0);
});

test('rootfs-only updates require valid, identical boot identities', t => {
  const f = fixture(t);
  const image = join(f.root, 'image.ext4.gz');
  const identity = 'a'.repeat(64);
  assert.throws(() => readBootIdentity(image), /Missing/);
  writeFileSync(`${image}.boot-id`, 'invalid\n');
  assert.throws(() => readBootIdentity(image), /Invalid/);
  writeFileSync(`${image}.boot-id`, `${identity}\n`);
  assert.equal(readBootIdentity(image), identity);
  assert.doesNotThrow(() => assertBootCompatibility(identity, `${identity}\n`));
  for (const actual of [null, '', 'b'.repeat(64), `${identity}\nextra`]) {
    assert.throws(() => assertBootCompatibility(identity, actual), /Flash the full/);
  }
  assert.throws(() => assertBootCompatibility('', ''), /Flash the full/);
});

test('profile files keep HAT and HyperPixel GPIO overlays mutually exclusive', () => {
  const picade = readFileSync(join(hardwareFiles, 'picade.txt'), 'utf8');
  const hyperpixel = readFileSync(join(hardwareFiles, 'hyperpixel.txt'), 'utf8');
  const hdmi = readFileSync(join(hardwareFiles, 'hdmi.txt'), 'utf8');
  assert.match(picade, /\[pi4\]\ndtparam=audio=off\ndtoverlay=picade,noactled/);
  assert.doesNotMatch(picade, /dtoverlay=vc4-kms-dpi/);
  assert.match(hyperpixel, /dtoverlay=vc4-kms-dpi-hyperpixel4/);
  assert.doesNotMatch(hyperpixel, /dtoverlay=picade/);
  assert.deepEqual(hdmi.match(/^dtoverlay=.*$/gm), ['dtoverlay=spacewars-profile-hdmi']);
  for (const [name, code] of Object.entries({ button1: 304, button2: 305, button3: 308, button4: 307, button5: 310, button6: 311, coin: 314, start: 315 })) {
    assert.ok(picade.includes(`dtparam=${name}=${code}\n`));
  }
});

test('Picade udev identities separate the gamepad from utility and power keys', () => {
  const rules = readFileSync(join(hardwareFiles, '70-spacewars-picade.rules'), 'utf8')
    .split('\n').filter(line => line.startsWith('SUBSYSTEM'));
  assert.equal(rules.length, 2);
  const gamepad = rules.find(line => line.includes('ATTRS{name}=="Space-Wars Picade"'));
  const keyboard = rules.find(line => line.includes('ATTRS{name}=="Space-Wars Picade Keys"'));
  assert.ok(gamepad && keyboard);
  assert.ok(gamepad.includes('ENV{ID_INPUT_JOYSTICK}="1"'));
  assert.ok(gamepad.includes('ENV{ID_INPUT_KEYBOARD}=""'));
  assert.ok(gamepad.includes('ENV{ID_INPUT_KEY}=""'));
  assert.ok(!gamepad.includes('power-switch'));
  assert.ok(keyboard.includes('ENV{ID_INPUT_KEYBOARD}="1"'));
  assert.ok(keyboard.includes('ENV{ID_INPUT_JOYSTICK}=""'));
  assert.ok(keyboard.includes('TAG+="power-switch"'));
});

test('backlight udev rule, hardware recipe, and kiosk failsafe scope permissions without touching /boot', () => {
  const rules = readFileSync(join(hardwareFiles, '71-spacewars-backlight.rules'), 'utf8')
    .split('\n').filter(line => line.trim() && !line.trim().startsWith('#'));
  assert.equal(rules.length, 1);
  assert.match(rules[0], /ACTION=="add"/);
  assert.doesNotMatch(rules[0], /change/);
  assert.match(rules[0], /SUBSYSTEM=="backlight"/);
  assert.match(rules[0], /KERNEL=="backlight"/);
  assert.match(rules[0], /chgrp spacewars \/sys\$devpath\/brightness \/sys\$devpath\/bl_power/);
  assert.match(rules[0], /chmod 0660 \/sys\$devpath\/brightness \/sys\$devpath\/bl_power/);

  const recipe = readFileSync(join(YOCTO_DIR, 'meta-spacewars/recipes-spacewars/spacewars-hardware/spacewars-hardware.bb'), 'utf8');
  assert.match(recipe, /file:\/\/71-spacewars-backlight\.rules/);
  assert.match(recipe, /71-spacewars-backlight\.rules \$\{D\}\$\{nonarch_base_libdir\}\/udev\/rules\.d\//);

  const kiosk = readFileSync(join(YOCTO_DIR, 'meta-spacewars/recipes-spacewars/spacewars/files/spacewars-kiosk.service'), 'utf8');
  assert.match(kiosk, /^ExecStopPost=-\/bin\/sh -c '.*\/sys\/class\/backlight\/backlight.*bl_power.*max_brightness.*>.*brightness"; fi'$/m);
});

test('HyperPixel hardware fallback grants backlight permissions without getent', t => {
  const f = fixture(t, 'hyperpixel');
  const backlight = join(f.sys, 'class/backlight/backlight');
  mkdirSync(backlight, { recursive: true });
  writeFileSync(join(backlight, 'bl_power'), '4\n');
  writeFileSync(join(backlight, 'brightness'), '0\n');

  const bin = join(f.root, 'bin');
  const log = join(f.root, 'perm.log');
  mkdirSync(bin, { recursive: true });
  for (const cmd of ['cat', 'grep', 'mkdir', 'mktemp', 'mv', 'rm', 'sed', 'sleep', 'tr']) {
    const resolved = execFileSync('sh', ['-c', `command -v ${cmd}`], { encoding: 'utf8' }).trim();
    writeFileSync(join(bin, cmd), `#!/bin/sh\nexec "${resolved}" "$@"\n`, { mode: 0o755 });
  }
  writeFileSync(join(bin, 'id'), '#!/bin/sh\necho 0\n', { mode: 0o755 });
  writeFileSync(join(bin, 'chgrp'), `#!/bin/sh\necho "chgrp $*" >> "${log}"\n`, { mode: 0o755 });
  writeFileSync(join(bin, 'chmod'), `#!/bin/sh\necho "chmod $*" >> "${log}"\n`, { mode: 0o755 });

  const result = spawnSync('/bin/sh', [join(hardwareFiles, 'spacewars-hardware.sh')], {
    encoding: 'utf8',
    env: {
      PATH: bin,
      SPACEWARS_BOOT_DIR: f.boot,
      SPACEWARS_HARDWARE_RUN_DIR: f.run,
      SPACEWARS_SYS_DIR: f.sys,
    },
  });
  assert.equal(result.status, 0, result.stderr);
  const calls = readFileSync(log, 'utf8');
  assert.match(calls, new RegExp(`chgrp spacewars ${backlight}/brightness ${backlight}/bl_power`));
  assert.match(calls, new RegExp(`chmod 0660 ${backlight}/brightness ${backlight}/bl_power`));
});

test('flash help documents explicit hardware selection without accessing disks or saved settings', () => {
  const output = execFileSync(process.execPath, [join(YOCTO_DIR, 'scripts/flash.mjs'), '--help'], { encoding: 'utf8' });
  assert.match(output, /--profile/);
  assert.match(output, /picade/);
  assert.match(output, /--boot-medium/);
});
