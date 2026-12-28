#!/usr/bin/env node
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { verifyBackports } from './backports.mjs';
import { execFileSync } from 'node:child_process';

const outputPath = process.argv[2] ?? 'target/sbom/900word-sbom.json';
const cargoMetadata = JSON.parse(
  execFileSync('cargo', ['metadata', '--locked', '--format-version', '1'], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024
  })
);
const packageLock = JSON.parse(readFileSync('package-lock.json', 'utf8'));
const projectVersion = JSON.parse(readFileSync('package.json', 'utf8')).version;
if (!projectVersion || packageLock.version !== projectVersion || packageLock.packages?.['']?.version !== projectVersion) {
  throw new Error('The npm lockfile must match the release version');
}

const backports = verifyBackports(cargoMetadata);
const cargoPackages = cargoMetadata.packages.map((pkg) => ({
  ecosystem: 'cargo',
  name: pkg.name,
  version: pkg.version,
  license: pkg.license ?? null,
  repository: pkg.repository ?? null,
  ...(backports.get(pkg.id) ?? {
    source: cargoMetadata.workspace_members.includes(pkg.id) ? 'workspace' : pkg.source
  })
}));

// npm records both the workspace and a versionless symlink to it. Only the
// workspace represents a package. Nested installs use the innermost name.
const npmPackages = Object.entries(packageLock.packages)
  .filter(([path, pkg]) => path !== '' && !pkg.link)
  .map(([path, pkg]) => ({
    ecosystem: 'npm',
    name: pkg.name ?? path.split('node_modules/').at(-1),
    version: pkg.version,
    license: pkg.license ?? null,
    resolved: pkg.resolved ?? null
  }));

const packages = [...cargoPackages, ...npmPackages];
for (const pkg of packages) {
  if (!pkg.name || !pkg.version) throw new Error('Every SBOM package needs a name and version');
  // Refuse local paths and credential-bearing locators in release assets.
  if (pkg.ecosystem === 'cargo' && !pkg.source) throw new Error('Unrecognized local crate');
  const local = pkg.source === 'workspace' || pkg.backport;
  for (const locator of [pkg.resolved, pkg.repository, local ? null : pkg.source]) {
    if (!locator) continue;
    const value = locator.replace(/^registry\+/, '');
    const url = URL.canParse(value) && new URL(value);
    if (!url || !['https:', 'http:'].includes(url.protocol) || url.username || url.password || url.search) {
      throw new Error('SBOM contains a non-public or unsupported package locator');
    }
  }
}

// Keep ordering independent of the build machine's locale.
const key = pkg => [pkg.ecosystem, pkg.name, pkg.version].join(':');
const sbom = {
  schema: '900word.bootstrap-sbom.v1',
  project: '900Word',
  version: projectVersion,
  source: 'generated from Cargo.lock and package-lock.json',
  package_counts: {
    cargo: cargoPackages.length,
    npm: npmPackages.length
  },
  packages: packages.sort((a, b) => key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0)
};

mkdirSync(dirname(outputPath), { recursive: true });
writeFileSync(outputPath, `${JSON.stringify(sbom, null, 2)}\n`);
console.log(`SBOM written to ${outputPath}`);
