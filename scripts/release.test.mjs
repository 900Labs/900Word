import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const read = file => JSON.parse(readFileSync(file, 'utf8'));
const version = read('package.json').version;
const tag = 'v' + version;
const wrong = tag + '-wrong';

function checkVersion(ref, cliTag) {
  const env = { ...process.env };
  delete env.GITHUB_REF;
  delete env.GITHUB_REF_TYPE;
  delete env.GITHUB_REF_NAME;
  const args = ['scripts/verify-version-consistency.mjs'];
  if (cliTag) args.push('--tag', cliTag);
  return spawnSync(process.execPath, args, { env: { ...env, ...ref }, encoding: 'utf8' });
}

test('local and hosted release refs agree with the workspace', () => {
  for (const ref of [
    {},
    { GITHUB_REF: 'refs/heads/main', GITHUB_REF_TYPE: 'branch', GITHUB_REF_NAME: 'main' },
    { GITHUB_REF: 'refs/tags/' + tag, GITHUB_REF_TYPE: 'tag', GITHUB_REF_NAME: tag }
  ]) {
    const result = checkVersion(ref, tag);
    assert.equal(result.status, 0, result.stderr);
  }
});

test('a correct CLI tag cannot mask a wrong or missing hosted tag', () => {
  for (const ref of [
    { GITHUB_REF: 'refs/tags/' + wrong, GITHUB_REF_NAME: tag },
    { GITHUB_REF: 'refs/tags/' + tag, GITHUB_REF_NAME: wrong },
    { GITHUB_REF_TYPE: 'tag' }
  ]) {
    const result = checkVersion(ref, tag);
    assert.equal(result.status, 1);
    assert.match(result.stderr, /release tag/);
  }
  assert.equal(checkVersion({}, wrong).status, 1);
});

test('the release inventory covers the locked packages without npm link duplicates', () => {
  const inventory = read('target/sbom/900word-sbom.json');
  assert.equal(inventory.version, version);
  const npm = inventory.packages.filter(pkg => pkg.ecosystem === 'npm');
  const cargo = inventory.packages.filter(pkg => pkg.ecosystem === 'cargo');
  assert.deepEqual(inventory.package_counts, { cargo: cargo.length, npm: npm.length });
  const expected = Object.entries(read('package-lock.json').packages)
    .filter(([path, pkg]) => path && !pkg.link)
    .map(([path, pkg]) => [pkg.name ?? path.replace(/^.*node_modules\//, ''), pkg.version]);
  assert.deepEqual(npm.map(pkg => [pkg.name, pkg.version]).sort(), expected.sort());
  const local = cargo.filter(pkg => pkg.source === 'workspace');
  assert.ok(local.length > 0 && local.every(pkg => pkg.version === version));
  assert.ok(inventory.packages.every(pkg => pkg.name && pkg.version));
});
