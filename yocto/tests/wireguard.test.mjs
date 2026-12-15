import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import {
  DEFAULT_STATION_PORT,
  NM_CONNECTION_FILENAME,
  NM_CONNECTION_ID,
  NM_INTERFACE_NAME,
  allocateUnitAddress,
  createRegistry,
  derivePublicKey,
  deterministicUuid,
  generateKeyPair,
  generatePresharedKey,
  isValidWireGuardKey,
  loadRegistry,
  mergeStationsToml,
  parseStationsToml,
  renderHubConfig,
  renderNmConnection,
  saveRegistry,
  stripTunnelFromStationsToml,
  validateRegistry,
} from '../scripts/wireguard.mjs';
import { revokeUnitRemote, syncUnit } from '../scripts/wireguard-cli.mjs';

function sampleRegistry() {
  const registry = createRegistry({
    endpoint: 'vpn.example.invalid:51820',
    subnet: '10.77.0.0/24',
  });
  const picade = generateKeyPair();
  const clock = generateKeyPair();
  const guest = generateKeyPair();
  registry.units['sw-picade'] = {
    station_name: 'Picade-1',
    address: allocateUnitAddress(registry),
    private_key: picade.privateKey,
    public_key: picade.publicKey,
    preshared_key: generatePresharedKey(),
    ssh_host: 'sw-picade.local',
    revoked: false,
  };
  registry.units['sw-clock'] = {
    station_name: 'Living-Room-Clock',
    address: allocateUnitAddress(registry),
    private_key: clock.privateKey,
    public_key: clock.publicKey,
    ssh_host: 'sw-clock.local',
    revoked: false,
  };
  registry.units['sw-revoked'] = {
    station_name: 'Old-Cabinet',
    address: allocateUnitAddress(registry),
    private_key: guest.privateKey,
    public_key: guest.publicKey,
    ssh_host: 'sw-revoked.local',
    revoked: true,
  };
  return registry;
}

test('X25519 WireGuard key generation, derivation and canonical base64 validation', () => {
  const pair = generateKeyPair();
  assert.ok(isValidWireGuardKey(pair.privateKey));
  assert.ok(isValidWireGuardKey(pair.publicKey));
  assert.equal(derivePublicKey(pair.privateKey), pair.publicKey);
  assert.ok(isValidWireGuardKey(generatePresharedKey()));

  // Non-canonical trailing base64 bits rejected by NetworkManager 1.46.6 must fail here too.
  assert.equal(isValidWireGuardKey('B'.repeat(43) + '='), false);
  assert.equal(isValidWireGuardKey('short'), false);
  assert.equal(isValidWireGuardKey('A'.repeat(44)), false);
  assert.equal(isValidWireGuardKey('A'.repeat(43) + '='), true);
});

test('registry validation enforces RFC 1918 private subnet, key integrity and saved-station cap', () => {
  const registry = sampleRegistry();
  assert.doesNotThrow(() => validateRegistry(registry));

  // Public IPv4 tunnel subnets are refused so the game never routes over public IPs.
  assert.throws(() => createRegistry({ endpoint: 'vpn.example.invalid:51820', subnet: '198.51.100.0/24' }), /RFC 1918/);

  // Mismatched public/private key fails.
  const badKey = structuredClone(registry);
  badKey.units['sw-picade'].public_key = generateKeyPair().publicKey;
  assert.throws(() => validateRegistry(badKey), /does not match/);

  // Duplicate IP fails.
  const dupIp = structuredClone(registry);
  dupIp.units['sw-clock'].address = dupIp.units['sw-picade'].address;
  assert.throws(() => validateRegistry(dupIp), /Duplicate tunnel address/);

  // Address colliding with hub fails.
  const hubIp = structuredClone(registry);
  hubIp.units['sw-clock'].address = '10.77.0.1';
  assert.throws(() => validateRegistry(hubIp), /Duplicate tunnel address/);

  // Station names with spaces are rejected by engine-client's stations/wire.rs::valid_name.
  const badName = structuredClone(registry);
  badName.units['sw-clock'].station_name = 'Bad Name';
  assert.throws(() => validateRegistry(badName), /invalid station_name/);

  // Exceeding 21 active units (20 saved peers per unit) fails.
  const crowded = createRegistry({ endpoint: 'vpn.example.invalid:51820', subnet: '10.77.0.0/24' });
  for (let i = 0; i < 22; i += 1) {
    const keys = generateKeyPair();
    crowded.units[`unit-${i}`] = {
      station_name: `Unit-${i}`,
      address: `10.77.0.${i + 2}`,
      private_key: keys.privateKey,
      public_key: keys.publicKey,
      revoked: false,
    };
  }
  assert.throws(() => validateRegistry(crowded), /caps saved peers at 20/);
});

test('renderNmConnection produces NM 1.46.6 WireGuard profile preserving Wi-Fi as primary', () => {
  const registry = sampleRegistry();
  const nm = renderNmConnection(registry, 'sw-picade');
  assert.match(nm, new RegExp(`^id=${NM_CONNECTION_ID}$`, 'm'));
  assert.match(nm, new RegExp(`^uuid=${deterministicUuid('sw-picade')}$`, 'm'));
  assert.match(nm, /^type=wireguard$/m);
  assert.match(nm, new RegExp(`^interface-name=${NM_INTERFACE_NAME}$`, 'm'));
  assert.match(nm, /^autoconnect=true$/m);
  assert.match(nm, /^autoconnect-retries=0$/m);
  assert.match(nm, /^private-key-flags=0$/m);
  assert.match(nm, /^endpoint=vpn\.example\.invalid:51820$/m);
  assert.match(nm, /^preshared-key-flags=0$/m);
  assert.match(nm, /^persistent-keepalive=25$/m);
  assert.match(nm, /^allowed-ips=10\.77\.0\.0\/24;$/m);
  assert.match(nm, /^address1=10\.77\.0\.2\/24$/m);
  assert.match(nm, /^never-default=true$/m);
  assert.match(nm, /^method=disabled$/m);

  // Revoked units can never be rendered for provisioning.
  assert.throws(() => renderNmConnection(registry, 'sw-revoked'), /revoked/);
});

test('renderHubConfig omits revoked peers and redacts private key by default', () => {
  const registry = sampleRegistry();
  const redacted = renderHubConfig(registry);
  assert.ok(!redacted.includes(registry.hub.private_key));
  assert.ok(redacted.includes(registry.units['sw-picade'].public_key));
  assert.ok(redacted.includes('AllowedIPs = 10.77.0.2/32'));
  assert.ok(redacted.includes(registry.units['sw-clock'].public_key));
  assert.ok(redacted.includes('AllowedIPs = 10.77.0.3/32'));
  assert.ok(!redacted.includes(registry.units['sw-revoked'].public_key));

  const full = renderHubConfig(registry, { includePrivateKey: true });
  assert.ok(full.includes(`PrivateKey = ${registry.hub.private_key}`));
});

test('mergeStationsToml preserves LAN saved stations and replaces only tunnel peers', () => {
  const registry = sampleRegistry();
  const existing = [
    'name = "My-Picade"',
    'port = 43587',
    '',
    '[[saved]]',
    'name = "LAN-Neighbor"',
    'address = "192.168.1.50:43587"',
    '',
    '[[saved]]',
    'name = "Stale-Tunnel-Peer"',
    'address = "10.77.0.99:43587"',
    '',
  ].join('\n');

  const merged = mergeStationsToml(existing, registry, 'sw-picade');
  const parsed = parseStationsToml(merged);
  assert.equal(parsed.name, 'My-Picade');
  assert.equal(parsed.port, DEFAULT_STATION_PORT);
  assert.deepEqual(parsed.saved, [
    { name: 'LAN-Neighbor', address: '192.168.1.50:43587' },
    { name: 'Living-Room-Clock', address: '10.77.0.3:43587' },
  ]);

  // Stripping tunnel entries leaves LAN saved stations untouched.
  const stripped = stripTunnelFromStationsToml(merged, registry.subnet);
  assert.deepEqual(parseStationsToml(stripped).saved, [
    { name: 'LAN-Neighbor', address: '192.168.1.50:43587' },
  ]);
});

test('saveRegistry writes 0600 JSON and round-trips through loadRegistry', t => {
  const dir = mkdtempSync(join(tmpdir(), 'spacewars-wg-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const path = join(dir, 'wireguard-peers.local.json');
  const registry = sampleRegistry();
  saveRegistry(path, registry);
  assert.equal(statSync(path).mode & 0o777, 0o600);
  assert.deepEqual(loadRegistry(path), registry);
  assert.ok(readFileSync(path, 'utf8').endsWith('\n'));
});

test('syncUnit and revokeUnitRemote stream secrets over stdin without exposing keys in argv', () => {
  const registry = sampleRegistry();
  const calls = [];
  const run = (program, args, options = {}) => {
    calls.push({ program, args, input: options.input });
    assert.equal(program, 'ssh');
    for (const arg of args) {
      assert.ok(!arg.includes(registry.units['sw-picade'].private_key), 'private key must never appear in argv');
      assert.ok(!arg.includes(registry.units['sw-picade'].preshared_key), 'preshared key must never appear in argv');
    }
    const remoteCmd = args.at(-1);
    if (remoteCmd.includes('if test -f')) {
      return '[[saved]]\nname = "LAN"\naddress = "192.168.1.10:43587"\n';
    }
    return '';
  };

  const synced = syncUnit(registry, 'sw-picade', { run });
  assert.equal(synced.peerCount, 1);
  assert.equal(calls.length, 4);
  assert.ok(calls[1].input.includes(registry.units['sw-picade'].private_key));
  assert.ok(calls[1].args.at(-1).includes(NM_CONNECTION_FILENAME));
  assert.ok(calls[2].input.includes('192.168.1.10:43587'));
  assert.ok(calls[2].input.includes('10.77.0.3:43587'));
  assert.ok(calls[3].args.at(-1).includes(`nmcli connection up '${NM_CONNECTION_ID}'`));

  calls.length = 0;
  revokeUnitRemote(registry, 'sw-picade', { run });
  assert.equal(calls.length, 3);
  assert.ok(calls[1].args.at(-1).includes(`rm -f '/data/NetworkManager/system-connections/${NM_CONNECTION_FILENAME}'`));
  assert.ok(calls[2].input.includes('192.168.1.10:43587'));
  assert.ok(!calls[2].input.includes('10.77.0.3:43587'));
});
