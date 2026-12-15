// Shared WireGuard tunnel configuration generator and validator for #890.
// Uses only Node built-ins (X25519 keygen via node:crypto) and never embeds
// keys, endpoints or unit identities in the repository.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, randomBytes } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';

export const SCHEMA_VERSION = 1;
export const DEFAULT_SUBNET = '10.77.0.0/24';
export const DEFAULT_STATION_PORT = 43587;
export const DEFAULT_MTU = 1420;
export const DEFAULT_KEEPALIVE = 25;
export const DEFAULT_HUB_LISTEN_PORT = 51820;
export const NM_CONNECTION_ID = 'spacewars-wg';
export const NM_INTERFACE_NAME = 'wg-sw';
export const NM_CONNECTION_FILENAME = 'spacewars-wg.nmconnection';
export const MAX_SAVED_STATIONS = 20;

// PKCS#8 DER prefix for a raw 32-byte X25519 private key (RFC 8410).
const X25519_PKCS8_PREFIX = Buffer.from('302e020100300506032b656e04220420', 'hex');

/**
 * Validates a canonical 32-byte base64 WireGuard key.
 * NetworkManager 1.46.6 rejects non-canonical trailing base64 bits silently, so
 * require an exact round-trip of 32 bytes.
 */
export function isValidWireGuardKey(value) {
  if (typeof value !== 'string' || value.length !== 44 || !/^[A-Za-z0-9+/]{43}=$/.test(value)) {
    return false;
  }
  const bytes = Buffer.from(value, 'base64');
  return bytes.length === 32 && bytes.toString('base64') === value;
}

/** Generates a new RFC 7748 X25519 keypair in WireGuard's 44-char base64 format. */
export function generateKeyPair() {
  const { privateKey, publicKey } = generateKeyPairSync('x25519');
  const priv = privateKey.export({ type: 'pkcs8', format: 'der' }).subarray(-32).toString('base64');
  const pub = publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
  return { privateKey: priv, publicKey: pub };
}

/** Generates a 32-byte random WireGuard preshared key. */
export function generatePresharedKey() {
  return randomBytes(32).toString('base64');
}

/** Derives the WireGuard public key corresponding to `privateKey`. */
export function derivePublicKey(privateKey) {
  if (!isValidWireGuardKey(privateKey)) {
    throw new Error('Invalid WireGuard private key.');
  }
  const raw = Buffer.from(privateKey, 'base64');
  const keyObj = createPrivateKey({
    key: Buffer.concat([X25519_PKCS8_PREFIX, raw]),
    format: 'der',
    type: 'pkcs8',
  });
  return createPublicKey(keyObj).export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
}

/** Deterministic RFC 4122 v4-shaped UUID so re-syncing updates one profile cleanly. */
export function deterministicUuid(unitId) {
  const digest = createHash('sha256').update(`spacewars-wg:${unitId}`).digest();
  digest[6] = (digest[6] & 0x0f) | 0x40;
  digest[8] = (digest[8] & 0x3f) | 0x80;
  const hex = digest.subarray(0, 16).toString('hex');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20, 32)}`;
}

export function parseIpv4(text) {
  if (typeof text !== 'string') return null;
  const parts = text.split('.');
  if (parts.length !== 4) return null;
  let value = 0;
  for (const part of parts) {
    if (!/^(0|[1-9]\d{0,2})$/.test(part)) return null;
    const octet = Number(part);
    if (octet > 255) return null;
    value = ((value << 8) | octet) >>> 0;
  }
  return value;
}

export function formatIpv4(value) {
  return [
    (value >>> 24) & 0xff,
    (value >>> 16) & 0xff,
    (value >>> 8) & 0xff,
    value & 0xff,
  ].join('.');
}

/** Matches `Ipv4Addr::is_private` (RFC 1918) accepted by `engine-client`'s `valid_address`. */
export function isPrivateIpv4(value) {
  const first = (value >>> 24) & 0xff;
  const second = (value >>> 16) & 0xff;
  return first === 10
    || (first === 172 && second >= 16 && second <= 31)
    || (first === 192 && second === 168);
}

export function parseCidr(text) {
  if (typeof text !== 'string') return null;
  const slash = text.indexOf('/');
  if (slash <= 0 || text.indexOf('/', slash + 1) !== -1) return null;
  const ip = parseIpv4(text.slice(0, slash));
  const prefixText = text.slice(slash + 1);
  if (ip === null || !/^\d{1,2}$/.test(prefixText)) return null;
  const prefix = Number(prefixText);
  if (prefix < 16 || prefix > 30) return null;
  const mask = prefix === 0 ? 0 : (0xffffffff << (32 - prefix)) >>> 0;
  const network = (ip & mask) >>> 0;
  const broadcast = (network | (~mask >>> 0)) >>> 0;
  return { ip, prefix, mask, network, broadcast };
}

export function isIpInSubnet(ipText, subnetText) {
  const ip = parseIpv4(ipText);
  const subnet = parseCidr(subnetText);
  if (ip === null || subnet === null) return false;
  return ((ip & subnet.mask) >>> 0) === subnet.network;
}

function isValidUnitId(value) {
  return typeof value === 'string' && /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,31}$/.test(value);
}

/** Matches `stations/wire.rs::valid_name`: 1..=32 ASCII `[A-Za-z0-9][A-Za-z0-9_-]*`. */
export function isValidStationName(value) {
  return typeof value === 'string' && /^[A-Za-z0-9][A-Za-z0-9_-]{0,31}$/.test(value);
}

export function isValidEndpoint(value) {
  if (typeof value !== 'string' || value.length === 0 || value.length > 255) return false;
  if (/[\s\x00-\x1f\x7f[\]]/.test(value)) return false;
  const colon = value.lastIndexOf(':');
  if (colon <= 0) return false;
  const host = value.slice(0, colon);
  const portText = value.slice(colon + 1);
  if (!/^[1-9]\d{0,4}$/.test(portText)) return false;
  const port = Number(portText);
  if (port < 1 || port > 65535) return false;
  return /^[a-zA-Z0-9.-]+$/.test(host) && !host.startsWith('.') && !host.endsWith('.') && !host.includes('..');
}

function isValidSshHost(value) {
  return typeof value === 'string' && value.length > 0 && value.length <= 255 && /^[a-zA-Z0-9._-]+$/.test(value);
}

/** Validates an entire `wireguard-peers.local.json` registry object. */
export function validateRegistry(registry) {
  if (!registry || typeof registry !== 'object' || Array.isArray(registry)) {
    throw new Error('WireGuard registry must be a JSON object.');
  }
  if (registry.schema !== SCHEMA_VERSION) {
    throw new Error(`Unsupported WireGuard registry schema: ${registry.schema} (expected ${SCHEMA_VERSION}).`);
  }
  const subnet = parseCidr(registry.subnet);
  if (!subnet || subnet.ip !== subnet.network) {
    throw new Error(`Invalid tunnel subnet "${registry.subnet}": expected a canonical IPv4 CIDR with prefix /16../30.`);
  }
  if (!isPrivateIpv4(subnet.network) || !isPrivateIpv4(subnet.broadcast)) {
    throw new Error(`Tunnel subnet "${registry.subnet}" must stay inside RFC 1918 private IPv4 space.`);
  }
  const stationPort = registry.station_port ?? DEFAULT_STATION_PORT;
  if (!Number.isInteger(stationPort) || stationPort < 1024 || stationPort > 65535) {
    throw new Error(`Invalid station_port: ${stationPort} (expected 1024..=65535).`);
  }
  const mtu = registry.mtu ?? DEFAULT_MTU;
  if (!Number.isInteger(mtu) || mtu < 1280 || mtu > 1420) {
    throw new Error(`Invalid WireGuard MTU: ${mtu} (expected 1280..=1420).`);
  }
  const keepalive = registry.keepalive ?? DEFAULT_KEEPALIVE;
  if (!Number.isInteger(keepalive) || keepalive < 0 || keepalive > 120) {
    throw new Error(`Invalid persistent keepalive: ${keepalive} (expected 0..=120 seconds).`);
  }

  const hub = registry.hub;
  if (!hub || typeof hub !== 'object' || Array.isArray(hub)) {
    throw new Error('WireGuard registry requires a "hub" object.');
  }
  if (!isValidEndpoint(hub.endpoint)) {
    throw new Error(`Invalid hub endpoint "${hub.endpoint}": expected "<host_or_ipv4>:<port>".`);
  }
  const hubCidr = parseCidr(hub.address);
  if (!hubCidr || hubCidr.prefix !== subnet.prefix || hubCidr.network !== subnet.network
      || hubCidr.ip === subnet.network || hubCidr.ip === subnet.broadcast) {
    throw new Error(`Hub address "${hub.address}" must be a host address inside ${registry.subnet}.`);
  }
  const listenPort = hub.listen_port ?? DEFAULT_HUB_LISTEN_PORT;
  if (!Number.isInteger(listenPort) || listenPort < 1 || listenPort > 65535) {
    throw new Error(`Invalid hub listen_port: ${listenPort}.`);
  }
  if (!isValidWireGuardKey(hub.public_key)) {
    throw new Error('Hub public_key is not a valid canonical 32-byte base64 WireGuard key.');
  }
  if (hub.private_key !== undefined) {
    if (!isValidWireGuardKey(hub.private_key)) {
      throw new Error('Hub private_key is not a valid canonical 32-byte base64 WireGuard key.');
    }
    if (derivePublicKey(hub.private_key) !== hub.public_key) {
      throw new Error('Hub private_key does not match hub public_key.');
    }
  }

  if (!registry.units || typeof registry.units !== 'object' || Array.isArray(registry.units)) {
    throw new Error('WireGuard registry requires a "units" object.');
  }
  const usedIps = new Map([[hubCidr.ip, 'hub']]);
  const usedNames = new Map();
  let activeCount = 0;

  for (const [unitId, unit] of Object.entries(registry.units)) {
    if (!isValidUnitId(unitId)) {
      throw new Error(`Invalid unit id "${unitId}".`);
    }
    if (!unit || typeof unit !== 'object' || Array.isArray(unit)) {
      throw new Error(`Unit "${unitId}" must be an object.`);
    }
    if (!isValidStationName(unit.station_name)) {
      throw new Error(`Unit "${unitId}" has invalid station_name "${unit.station_name}".`);
    }
    const ip = parseIpv4(unit.address);
    if (ip === null || ((ip & subnet.mask) >>> 0) !== subnet.network
        || ip === subnet.network || ip === subnet.broadcast) {
      throw new Error(`Unit "${unitId}" address "${unit.address}" must be a host IP inside ${registry.subnet}.`);
    }
    if (usedIps.has(ip)) {
      throw new Error(`Duplicate tunnel address ${unit.address} shared by "${usedIps.get(ip)}" and "${unitId}".`);
    }
    usedIps.set(ip, unitId);

    if (!isValidWireGuardKey(unit.private_key) || !isValidWireGuardKey(unit.public_key)) {
      throw new Error(`Unit "${unitId}" has an invalid WireGuard key.`);
    }
    if (derivePublicKey(unit.private_key) !== unit.public_key) {
      throw new Error(`Unit "${unitId}" private_key does not match public_key.`);
    }
    if (unit.preshared_key !== undefined && !isValidWireGuardKey(unit.preshared_key)) {
      throw new Error(`Unit "${unitId}" has an invalid preshared_key.`);
    }
    if (unit.ssh_host !== undefined && !isValidSshHost(unit.ssh_host)) {
      throw new Error(`Unit "${unitId}" has an invalid ssh_host "${unit.ssh_host}".`);
    }
    if (unit.revoked !== undefined && typeof unit.revoked !== 'boolean') {
      throw new Error(`Unit "${unitId}" revoked flag must be a boolean.`);
    }
    if (!unit.revoked) {
      if (usedNames.has(unit.station_name)) {
        throw new Error(`Duplicate active station_name "${unit.station_name}" on "${usedNames.get(unit.station_name)}" and "${unitId}".`);
      }
      usedNames.set(unit.station_name, unitId);
      activeCount += 1;
    }
  }

  if (activeCount > MAX_SAVED_STATIONS + 1) {
    throw new Error(`Too many active WireGuard units (${activeCount}); stations.toml caps saved peers at ${MAX_SAVED_STATIONS}.`);
  }

  return {
    subnet,
    stationPort,
    mtu,
    keepalive,
    hubCidr,
    listenPort,
  };
}

/** Allocates the lowest unused host IPv4 inside `registry.subnet`. */
export function allocateUnitAddress(registry) {
  const { subnet, hubCidr } = validateRegistry(registry);
  const used = new Set([hubCidr.ip]);
  for (const unit of Object.values(registry.units)) {
    const ip = parseIpv4(unit.address);
    if (ip !== null) used.add(ip);
  }
  for (let candidate = (subnet.network + 1) >>> 0; candidate < subnet.broadcast; candidate = (candidate + 1) >>> 0) {
    if (!used.has(candidate)) {
      return formatIpv4(candidate);
    }
  }
  throw new Error(`No free host addresses remain in ${registry.subnet}.`);
}

/** Creates a fresh registry structure for `init`. */
export function createRegistry({
  endpoint,
  subnet = DEFAULT_SUBNET,
  stationPort = DEFAULT_STATION_PORT,
  mtu = DEFAULT_MTU,
  keepalive = DEFAULT_KEEPALIVE,
  hubPublicKey,
  hubListenPort,
}) {
  const parsed = parseCidr(subnet);
  if (!parsed || parsed.ip !== parsed.network) {
    throw new Error(`Invalid tunnel subnet "${subnet}".`);
  }
  const endpointPort = isValidEndpoint(endpoint) ? Number(endpoint.slice(endpoint.lastIndexOf(':') + 1)) : DEFAULT_HUB_LISTEN_PORT;
  const hubAddress = `${formatIpv4((parsed.network + 1) >>> 0)}/${parsed.prefix}`;
  const hubKeys = hubPublicKey ? { publicKey: hubPublicKey, privateKey: undefined } : generateKeyPair();
  const registry = {
    schema: SCHEMA_VERSION,
    subnet,
    station_port: stationPort,
    mtu,
    keepalive,
    hub: {
      endpoint,
      address: hubAddress,
      listen_port: hubListenPort ?? endpointPort,
      public_key: hubKeys.publicKey,
      ...(hubKeys.privateKey ? { private_key: hubKeys.privateKey } : {}),
    },
    units: {},
  };
  validateRegistry(registry);
  return registry;
}

/**
 * Renders the NetworkManager 1.46.6 `.nmconnection` profile for one active unit.
 * Sets `never-default=true` and `ipv6.method=disabled` so Wi-Fi remains
 * NetworkManager's primary connection and OTA/Wi-Fi policy stays intact.
 */
export function renderNmConnection(registry, unitId) {
  const { subnet, mtu, keepalive } = validateRegistry(registry);
  const unit = registry.units[unitId];
  if (!unit) throw new Error(`Unknown WireGuard unit "${unitId}".`);
  if (unit.revoked) throw new Error(`WireGuard unit "${unitId}" is revoked and cannot be provisioned.`);

  const lines = [
    '[connection]',
    `id=${NM_CONNECTION_ID}`,
    `uuid=${deterministicUuid(unitId)}`,
    'type=wireguard',
    `interface-name=${NM_INTERFACE_NAME}`,
    'autoconnect=true',
    'autoconnect-retries=0',
    '',
    '[wireguard]',
    `mtu=${mtu}`,
    `private-key=${unit.private_key}`,
    'private-key-flags=0',
    '',
    `[wireguard-peer.${registry.hub.public_key}]`,
    `endpoint=${registry.hub.endpoint}`,
  ];
  if (unit.preshared_key) {
    lines.push(`preshared-key=${unit.preshared_key}`);
    lines.push('preshared-key-flags=0');
  }
  if (keepalive > 0) {
    lines.push(`persistent-keepalive=${keepalive}`);
  }
  lines.push(
    `allowed-ips=${registry.subnet};`,
    '',
    '[ipv4]',
    `address1=${unit.address}/${subnet.prefix}`,
    'method=manual',
    'never-default=true',
    '',
    '[ipv6]',
    'method=disabled',
    '',
    '[proxy]',
    '',
  );
  return lines.join('\n');
}

/**
 * Renders a standard `wg-quick` hub config (`wg0.conf`) containing only active
 * (non-revoked) units. Private key is redacted unless `includePrivateKey` is true.
 */
export function renderHubConfig(registry, { includePrivateKey = false } = {}) {
  const { listenPort, mtu } = validateRegistry(registry);
  const privateKeyLine = includePrivateKey && registry.hub.private_key
    ? `PrivateKey = ${registry.hub.private_key}`
    : '# PrivateKey = <set hub private key here>';
  const lines = [
    '# Space-Wars WireGuard hub configuration (generated from local registry).',
    '# Enable IPv4 forwarding on the hub (net.ipv4.ip_forward=1) so enrolled',
    '# stations can reach each other across the tunnel subnet.',
    '[Interface]',
    `Address = ${registry.hub.address}`,
    `ListenPort = ${listenPort}`,
    `MTU = ${mtu}`,
    privateKeyLine,
    '',
  ];
  for (const [unitId, unit] of Object.entries(registry.units).sort(([a], [b]) => a.localeCompare(b))) {
    if (unit.revoked) continue;
    lines.push(`# ${unitId} (${unit.station_name})`);
    lines.push('[Peer]');
    lines.push(`PublicKey = ${unit.public_key}`);
    if (unit.preshared_key) {
      lines.push(`PresharedKey = ${unit.preshared_key}`);
    }
    lines.push(`AllowedIPs = ${unit.address}/32`);
    lines.push('');
  }
  return lines.join('\n');
}

function unquoteTomlString(raw) {
  const trimmed = raw.trim();
  if (trimmed.length < 2) return null;
  const quote = trimmed[0];
  if ((quote !== '"' && quote !== "'") || trimmed[trimmed.length - 1] !== quote) return null;
  if (quote === "'") {
    const inner = trimmed.slice(1, -1);
    return inner.includes("'") ? null : inner;
  }
  try {
    return JSON.parse(trimmed);
  } catch {
    return null;
  }
}

function quoteTomlString(value) {
  return JSON.stringify(value);
}

/**
 * Parses `stations.toml` matching `crates/engine-client/src/stations.rs::Config`.
 * Rejects unknown top-level keys/sections to avoid silently losing manual config.
 */
export function parseStationsToml(text) {
  const config = {
    name: undefined,
    port: undefined,
    loopback_only: undefined,
    saved: [],
  };
  let inSaved = false;
  let currentSaved = null;

  const finishSaved = () => {
    if (!currentSaved) return;
    if (typeof currentSaved.name !== 'string' || typeof currentSaved.address !== 'string') {
      throw new Error('Malformed [[saved]] entry in stations.toml: expected name and address.');
    }
    config.saved.push(currentSaved);
    currentSaved = null;
  };

  for (const rawLine of text.split(/\r?\n/)) {
    let line = rawLine.trim();
    if (!line || line.startsWith('#')) continue;
    // Strip trailing inline comments outside quotes.
    let inSingle = false;
    let inDouble = false;
    let escaped = false;
    for (let i = 0; i < line.length; i += 1) {
      const ch = line[i];
      if (inDouble) {
        if (escaped) escaped = false;
        else if (ch === '\\') escaped = true;
        else if (ch === '"') inDouble = false;
      } else if (inSingle) {
        if (ch === "'") inSingle = false;
      } else if (ch === '"') {
        inDouble = true;
      } else if (ch === "'") {
        inSingle = true;
      } else if (ch === '#') {
        line = line.slice(0, i).trim();
        break;
      }
    }
    if (!line) continue;
    if (line === '[[saved]]') {
      finishSaved();
      inSaved = true;
      currentSaved = {};
      continue;
    }
    if (line.startsWith('[')) {
      throw new Error(`Unsupported section in stations.toml: ${line}`);
    }
    const eq = line.indexOf('=');
    if (eq <= 0) throw new Error(`Malformed line in stations.toml: ${line}`);
    const key = line.slice(0, eq).trim();
    const val = line.slice(eq + 1).trim();
    if (!inSaved) {
      if (key === 'name') {
        const parsed = unquoteTomlString(val);
        if (parsed === null) throw new Error(`Invalid name in stations.toml: ${val}`);
        config.name = parsed;
      } else if (key === 'port') {
        if (!/^\d+$/.test(val)) throw new Error(`Invalid port in stations.toml: ${val}`);
        config.port = Number(val);
      } else if (key === 'loopback_only') {
        if (val !== 'true' && val !== 'false') throw new Error(`Invalid loopback_only in stations.toml: ${val}`);
        config.loopback_only = val === 'true';
      } else {
        throw new Error(`Unsupported key in stations.toml: ${key}`);
      }
    } else if (key === 'name' || key === 'address') {
      const parsed = unquoteTomlString(val);
      if (parsed === null) throw new Error(`Invalid [[saved]].${key} in stations.toml: ${val}`);
      currentSaved[key] = parsed;
    } else {
      throw new Error(`Unsupported [[saved]] key in stations.toml: ${key}`);
    }
  }
  finishSaved();
  return config;
}

export function formatStationsToml(config) {
  const lines = [];
  if (config.name !== undefined) lines.push(`name = ${quoteTomlString(config.name)}`);
  if (config.port !== undefined) lines.push(`port = ${config.port}`);
  if (config.loopback_only !== undefined) lines.push(`loopback_only = ${config.loopback_only}`);
  for (const station of config.saved) {
    if (lines.length > 0) lines.push('');
    lines.push('[[saved]]');
    lines.push(`name = ${quoteTomlString(station.name)}`);
    lines.push(`address = ${quoteTomlString(station.address)}`);
  }
  return lines.length > 0 ? `${lines.join('\n')}\n` : '';
}

function addressIp(socketAddr) {
  const colon = socketAddr.lastIndexOf(':');
  return colon > 0 ? socketAddr.slice(0, colon) : '';
}

/**
 * Merges active WireGuard tunnel peers into `existingText` (`stations.toml`),
 * preserving existing top-level keys and non-tunnel LAN `[[saved]]` entries.
 */
export function mergeStationsToml(existingText, registry, unitId) {
  const { stationPort } = validateRegistry(registry);
  const self = registry.units[unitId];
  if (!self) throw new Error(`Unknown WireGuard unit "${unitId}".`);
  if (self.revoked) throw new Error(`WireGuard unit "${unitId}" is revoked.`);

  const parsed = parseStationsToml(existingText || '');
  if (parsed.name === undefined) {
    parsed.name = self.station_name;
  }
  const nonTunnel = parsed.saved.filter(entry => !isIpInSubnet(addressIp(entry.address), registry.subnet));
  const tunnelPeers = Object.entries(registry.units)
    .filter(([id, unit]) => id !== unitId && !unit.revoked)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([, unit]) => ({
      name: unit.station_name,
      address: `${unit.address}:${stationPort}`,
    }));
  const merged = [...nonTunnel, ...tunnelPeers];
  if (merged.length > MAX_SAVED_STATIONS) {
    throw new Error(`Merging tunnel peers would produce ${merged.length} saved stations (limit ${MAX_SAVED_STATIONS}).`);
  }
  parsed.saved = merged;
  return formatStationsToml(parsed);
}

/** Removes all `[[saved]]` entries belonging to `subnet` from `stations.toml`. */
export function stripTunnelFromStationsToml(existingText, subnet) {
  if (!parseCidr(subnet)) throw new Error(`Invalid tunnel subnet "${subnet}".`);
  const parsed = parseStationsToml(existingText || '');
  parsed.saved = parsed.saved.filter(entry => !isIpInSubnet(addressIp(entry.address), subnet));
  return formatStationsToml(parsed);
}

export function loadRegistry(path) {
  const registry = JSON.parse(readFileSync(path, 'utf8'));
  validateRegistry(registry);
  return registry;
}

export function saveRegistry(path, registry) {
  validateRegistry(registry);
  writeFileSync(path, `${JSON.stringify(registry, null, 2)}\n`, { mode: 0o600 });
}
