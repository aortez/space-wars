#!/usr/bin/env node
// Workstation CLI to enroll, sync, inspect and revoke Space-Wars units on a
// kernel WireGuard tunnel (#890). Keeps all keys and addresses strictly in
// yocto/wireguard-peers.local.json (gitignored, 0600) and installs files on
// live units over SSH as swadmin without exposing secrets in argv or logs.
import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { ADMIN_USER } from './flash-storage.mjs';
import { YOCTO_DIR } from './paths.mjs';
import {
  DEFAULT_KEEPALIVE,
  DEFAULT_MTU,
  DEFAULT_STATION_PORT,
  DEFAULT_SUBNET,
  NM_CONNECTION_FILENAME,
  NM_CONNECTION_ID,
  NM_INTERFACE_NAME,
  allocateUnitAddress,
  createRegistry,
  generateKeyPair,
  generatePresharedKey,
  loadRegistry,
  mergeStationsToml,
  renderHubConfig,
  renderNmConnection,
  saveRegistry,
  stripTunnelFromStationsToml,
  validateRegistry,
} from './wireguard.mjs';

export const DEFAULT_REGISTRY_PATH = join(YOCTO_DIR, 'wireguard-peers.local.json');
const REMOTE_NM_PATH = `/data/NetworkManager/system-connections/${NM_CONNECTION_FILENAME}`;
const REMOTE_STATIONS_PATH = '/data/spacewars/config/stations.toml';

function usage() {
  console.log(`Space-Wars WireGuard Tunnel Tool (#890)

Usage:
  node scripts/wireguard-cli.mjs init --endpoint <host:port> [--subnet 10.77.0.0/24] [--hub-pubkey <key>]
  node scripts/wireguard-cli.mjs enroll <unit-id> [--station-name <name>] [--address <ip>] [--ssh-host <host>] [--psk]
  node scripts/wireguard-cli.mjs sync [<unit-id> | --all] [--dry-run]
  node scripts/wireguard-cli.mjs revoke <unit-id> [--push] [--dry-run]
  node scripts/wireguard-cli.mjs hub-config [--include-private-key]
  node scripts/wireguard-cli.mjs status [<unit-id> | --all]

Global options:
  --registry <path>   Override registry path (default: yocto/wireguard-peers.local.json)
  -h, --help          Show this help
`);
}

function argValue(args, flag) {
  const index = args.indexOf(flag);
  if (index === -1) return undefined;
  const value = args[index + 1];
  if (!value || value.startsWith('--')) {
    throw new Error(`${flag} requires a value.`);
  }
  return value;
}

function positionalArgs(args, valueFlags) {
  const result = [];
  for (let i = 0; i < args.length; i += 1) {
    const token = args[i];
    if (valueFlags.has(token)) {
      i += 1;
      continue;
    }
    if (token.startsWith('-')) continue;
    result.push(token);
  }
  return result;
}

function sshExec(host, remoteCommand, { input, run = execFileSync } = {}) {
  return run(
    'ssh',
    [
      '-o', 'BatchMode=yes',
      '-o', 'ConnectTimeout=8',
      `${ADMIN_USER}@${host}`,
      remoteCommand,
    ],
    {
      encoding: 'utf8',
      input,
      stdio: ['pipe', 'pipe', 'pipe'],
      env: { ...process.env, LC_ALL: 'C' },
    },
  );
}

function targetUnits(registry, unitArg, allFlag, { includeRevoked = false } = {}) {
  const ids = Object.keys(registry.units).sort();
  if (allFlag) {
    return ids.filter(id => includeRevoked || !registry.units[id].revoked);
  }
  if (!unitArg) {
    throw new Error('Specify a <unit-id> or pass --all.');
  }
  if (!registry.units[unitArg]) {
    throw new Error(`Unknown unit "${unitArg}" in registry.`);
  }
  if (!includeRevoked && registry.units[unitArg].revoked) {
    throw new Error(`Unit "${unitArg}" is revoked.`);
  }
  return [unitArg];
}

function sshHostFor(unitId, unit) {
  return unit.ssh_host ?? `${unitId}.local`;
}

export function syncUnit(registry, unitId, { dryRun = false, run = execFileSync } = {}) {
  validateRegistry(registry);
  const unit = registry.units[unitId];
  const host = sshHostFor(unitId, unit);
  const nmText = renderNmConnection(registry, unitId);

  if (dryRun) {
    return {
      unitId,
      host,
      dryRun: true,
      nmPath: REMOTE_NM_PATH,
      stationsPath: REMOTE_STATIONS_PATH,
      peerCount: Object.entries(registry.units).filter(([id, u]) => id !== unitId && !u.revoked).length,
    };
  }

  // Read existing stations.toml (if present) without altering non-tunnel LAN entries.
  const existingStations = sshExec(
    host,
    `if test -f '${REMOTE_STATIONS_PATH}'; then cat '${REMOTE_STATIONS_PATH}'; fi`,
    { run },
  );
  const mergedStations = mergeStationsToml(existingStations, registry, unitId);

  // Stream the WireGuard profile via stdin so private keys never enter argv/logs.
  sshExec(
    host,
    [
      'sudo install -d -o 0 -g 0 -m 700 /data/NetworkManager/system-connections',
      `sudo sh -c 'tmp=$(mktemp /data/NetworkManager/system-connections/.spacewars-wg.XXXXXX) && chmod 600 "$tmp" && cat > "$tmp" && chown 0:0 "$tmp" && mv -f "$tmp" "${REMOTE_NM_PATH}"'`,
    ].join(' && '),
    { input: nmText, run },
  );

  // Atomically update stations.toml owned by spacewars (1000:1000).
  sshExec(
    host,
    [
      'sudo install -d -o 1000 -g 1000 -m 755 /data/spacewars/config',
      `sudo sh -c 'tmp=$(mktemp /data/spacewars/config/.stations.toml.XXXXXX) && chmod 644 "$tmp" && cat > "$tmp" && chown 1000:1000 "$tmp" && mv -f "$tmp" "${REMOTE_STATIONS_PATH}"'`,
    ].join(' && '),
    { input: mergedStations, run },
  );

  // Reload NetworkManager profiles and activate the WireGuard profile without touching Wi-Fi.
  sshExec(
    host,
    `sudo nmcli connection reload && sudo nmcli connection up '${NM_CONNECTION_ID}'`,
    { run },
  );

  return {
    unitId,
    host,
    dryRun: false,
    nmPath: REMOTE_NM_PATH,
    stationsPath: REMOTE_STATIONS_PATH,
    peerCount: Object.entries(registry.units).filter(([id, u]) => id !== unitId && !u.revoked).length,
  };
}

export function revokeUnitRemote(registry, unitId, { dryRun = false, run = execFileSync } = {}) {
  const unit = registry.units[unitId];
  const host = sshHostFor(unitId, unit);
  if (dryRun) {
    return { unitId, host, dryRun: true };
  }
  const existingStations = sshExec(
    host,
    `if test -f '${REMOTE_STATIONS_PATH}'; then cat '${REMOTE_STATIONS_PATH}'; fi`,
    { run },
  );
  const stripped = stripTunnelFromStationsToml(existingStations, registry.subnet);
  sshExec(
    host,
    `sudo nmcli connection down '${NM_CONNECTION_ID}' >/dev/null 2>&1 || true; sudo rm -f '${REMOTE_NM_PATH}' && sudo nmcli connection reload`,
    { run },
  );
  sshExec(
    host,
    `sudo install -d -o 1000 -g 1000 -m 755 /data/spacewars/config && sudo sh -c 'tmp=$(mktemp /data/spacewars/config/.stations.toml.XXXXXX) && chmod 644 "$tmp" && cat > "$tmp" && chown 1000:1000 "$tmp" && mv -f "$tmp" "${REMOTE_STATIONS_PATH}"'`,
    { input: stripped, run },
  );
  return { unitId, host, dryRun: false };
}

function cmdInit(args, registryPath) {
  if (existsSync(registryPath) && !args.includes('--force')) {
    throw new Error(`Registry already exists at ${registryPath}. Pass --force to overwrite.`);
  }
  const endpoint = argValue(args, '--endpoint');
  if (!endpoint) throw new Error('init requires --endpoint <host:port>.');
  const subnet = argValue(args, '--subnet') ?? DEFAULT_SUBNET;
  const stationPort = Number(argValue(args, '--station-port') ?? DEFAULT_STATION_PORT);
  const mtu = Number(argValue(args, '--mtu') ?? DEFAULT_MTU);
  const keepalive = Number(argValue(args, '--keepalive') ?? DEFAULT_KEEPALIVE);
  const hubPublicKey = argValue(args, '--hub-pubkey');
  const hubListenPortArg = argValue(args, '--hub-listen-port');
  const registry = createRegistry({
    endpoint,
    subnet,
    stationPort,
    mtu,
    keepalive,
    hubPublicKey,
    hubListenPort: hubListenPortArg ? Number(hubListenPortArg) : undefined,
  });
  saveRegistry(registryPath, registry);
  console.log(`Initialized WireGuard registry at ${registryPath}`);
  console.log(`  Subnet:     ${registry.subnet}`);
  console.log(`  Hub:        ${registry.hub.address} (${registry.hub.endpoint})`);
  console.log(`  Hub pubkey: ${registry.hub.public_key}`);
}

function cmdEnroll(args, registryPath) {
  const [unitId] = positionalArgs(args, new Set(['--station-name', '--address', '--ssh-host']));
  if (!unitId) throw new Error('enroll requires <unit-id>.');
  const registry = loadRegistry(registryPath);
  const existing = registry.units[unitId];
  if (existing && !existing.revoked && !args.includes('--rotate')) {
    throw new Error(`Unit "${unitId}" is already enrolled (${existing.address}). Pass --rotate to replace its keypair.`);
  }
  const stationName = argValue(args, '--station-name') ?? existing?.station_name ?? unitId;
  const address = argValue(args, '--address') ?? existing?.address ?? allocateUnitAddress(registry);
  const sshHost = argValue(args, '--ssh-host') ?? existing?.ssh_host ?? `${unitId}.local`;
  const keys = generateKeyPair();
  const usePsk = args.includes('--psk');

  registry.units[unitId] = {
    station_name: stationName,
    address,
    private_key: keys.privateKey,
    public_key: keys.publicKey,
    ...(usePsk ? { preshared_key: generatePresharedKey() } : {}),
    ssh_host: sshHost,
    revoked: false,
  };
  saveRegistry(registryPath, registry);
  console.log(`Enrolled "${unitId}" (${stationName}):`);
  console.log(`  Tunnel IP:  ${address}`);
  console.log(`  Public key: ${keys.publicKey}`);
  console.log(`  SSH host:   ${sshHost}`);
  console.log(`  PSK:        ${usePsk ? 'enabled' : 'none'}`);
  console.log('Next: update the hub with "hub-config", then run "sync --all".');
}

function cmdSync(args, registryPath) {
  const registry = loadRegistry(registryPath);
  const dryRun = args.includes('--dry-run');
  const all = args.includes('--all');
  const [unitArg] = positionalArgs(args, new Set());
  const units = targetUnits(registry, unitArg, all);
  for (const unitId of units) {
    const result = syncUnit(registry, unitId, { dryRun });
    if (dryRun) {
      console.log(`[dry-run] Would sync ${result.unitId} (${result.host}): ${result.nmPath}, ${result.stationsPath} (${result.peerCount} tunnel peers)`);
    } else {
      console.log(`Synced ${result.unitId} (${result.host}): ${NM_CONNECTION_ID} active, ${result.peerCount} tunnel peer(s) saved.`);
    }
  }
}

function cmdRevoke(args, registryPath) {
  const [unitId] = positionalArgs(args, new Set());
  if (!unitId) throw new Error('revoke requires <unit-id>.');
  const dryRun = args.includes('--dry-run');
  const push = args.includes('--push');
  const registry = loadRegistry(registryPath);
  const unit = registry.units[unitId];
  if (!unit) throw new Error(`Unknown unit "${unitId}".`);
  if (!dryRun) {
    unit.revoked = true;
    saveRegistry(registryPath, registry);
  }
  console.log(`${dryRun ? '[dry-run] Would revoke' : 'Revoked'} "${unitId}" (${unit.address}) in registry.`);
  console.log('Important: apply the updated "hub-config" on the WireGuard hub immediately to cut off tunnel access.');
  if (push) {
    const res = revokeUnitRemote(registry, unitId, { dryRun });
    console.log(`${dryRun ? '[dry-run] Would remove' : 'Removed'} ${NM_CONNECTION_ID} and tunnel peers from ${res.unitId} (${res.host}).`);
    for (const activeId of Object.keys(registry.units).sort()) {
      if (activeId === unitId || registry.units[activeId].revoked) continue;
      const peerRes = syncUnit(registry, activeId, { dryRun });
      console.log(`${dryRun ? '[dry-run] Would update' : 'Updated'} peer list on ${peerRes.unitId} (${peerRes.host}).`);
    }
  }
}

function cmdHubConfig(args, registryPath) {
  const registry = loadRegistry(registryPath);
  const includePrivateKey = args.includes('--include-private-key');
  process.stdout.write(renderHubConfig(registry, { includePrivateKey }));
}

function cmdStatus(args, registryPath) {
  const registry = loadRegistry(registryPath);
  const all = args.includes('--all');
  const [unitArg] = positionalArgs(args, new Set());
  const units = targetUnits(registry, unitArg, all);
  for (const unitId of units) {
    const unit = registry.units[unitId];
    const host = sshHostFor(unitId, unit);
    const out = sshExec(
      host,
      [
        `ip addr show dev '${NM_INTERFACE_NAME}' 2>&1 || true`,
        "nmcli -t -f NAME,TYPE,DEVICE,STATE connection show --active 2>&1 || true",
        "busctl get-property org.freedesktop.NetworkManager /org/freedesktop/NetworkManager org.freedesktop.NetworkManager PrimaryConnectionType 2>&1 || true",
      ].join(' && echo --- && '),
    ).trim();
    console.log(`=== ${unitId} (${host}, expected ${unit.address}) ===`);
    console.log(out);
  }
}

function main() {
  const raw = process.argv.slice(2);
  if (raw.length === 0 || raw.includes('-h') || raw.includes('--help')) {
    usage();
    return;
  }
  const registryPath = resolve(argValue(raw, '--registry') ?? DEFAULT_REGISTRY_PATH);
  const filtered = [];
  for (let i = 0; i < raw.length; i += 1) {
    if (raw[i] === '--registry') {
      i += 1;
      continue;
    }
    filtered.push(raw[i]);
  }
  const [command, ...rest] = filtered;
  switch (command) {
    case 'init': cmdInit(rest, registryPath); break;
    case 'enroll': cmdEnroll(rest, registryPath); break;
    case 'sync': cmdSync(rest, registryPath); break;
    case 'revoke': cmdRevoke(rest, registryPath); break;
    case 'hub-config': cmdHubConfig(rest, registryPath); break;
    case 'status': cmdStatus(rest, registryPath); break;
    default:
      throw new Error(`Unknown command "${command}". Run with --help for usage.`);
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  try {
    main();
  } catch (err) {
    console.error(err.message);
    process.exit(1);
  }
}
