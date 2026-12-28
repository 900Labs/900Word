#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const rootDir = fileURLToPath(new URL('..', import.meta.url));

const checks = [];
const errors = [];

const versionPattern = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;

const formatVersion = (value) => {
  if (typeof value !== 'string' || value.trim() === '') {
    return '<missing>';
  }

  return /^[0-9A-Za-z][0-9A-Za-z.+-]*$/.test(value) ? value : '<non-version value>';
};

const readText = (relativePath) => {
  try {
    return fs.readFileSync(path.join(rootDir, relativePath), 'utf8');
  } catch (error) {
    const reason = error && typeof error === 'object' && 'code' in error ? error.code : 'read failed';
    errors.push(`unable to read ${relativePath}: ${reason}`);
    return undefined;
  }
};

const readJson = (relativePath) => {
  const text = readText(relativePath);
  if (text === undefined) {
    return undefined;
  }

  try {
    return JSON.parse(text);
  } catch (error) {
    const reason = error instanceof SyntaxError ? error.message : 'invalid JSON';
    errors.push(`unable to parse ${relativePath}: ${reason}`);
    return undefined;
  }
};

const rootPackage = readJson('package.json');
const expectedVersion = typeof rootPackage?.version === 'string' ? rootPackage.version : undefined;

const addCheck = (label, actual, source, expected = expectedVersion) => {
  checks.push({ label, actual, source });
  if (!expected || actual !== expected) {
    errors.push(`${label} in ${source} is ${formatVersion(actual)}; expected ${formatVersion(expected)}`);
  }
};

const matchRequired = (text, pattern, label, source) => {
  if (text === undefined) {
    return undefined;
  }

  const match = text.match(pattern);
  if (!match) {
    errors.push(`${label} in ${source} was not found`);
    return undefined;
  }
  return match[1];
};

const tomlSection = (text, name, source) => {
  if (text === undefined) return undefined;
  const header = `[${name}]`;
  const section = text.split(/(?=^\[)/m).find((part) => part.startsWith(header));
  if (section === undefined) {
    errors.push(`${header} in ${source} was not found`);
  }
  return section?.slice(header.length);
};

const tomlName = /^\s*name\s*=\s*"([^"\r\n]+)"/m;
const tomlVersion = /^\s*version\s*=\s*"([^"\r\n]+)"/m;

if (!expectedVersion) {
  errors.push('root package version in package.json is <missing>; expected a non-empty version string');
} else if (!versionPattern.test(expectedVersion)) {
  errors.push(`root package version in package.json is ${formatVersion(expectedVersion)}; expected semver-like x.y.z`);
} else {
  addCheck('root package version', expectedVersion, 'package.json');
}

const packageLock = readJson('package-lock.json');
if (packageLock) {
  addCheck('package-lock top-level version', packageLock.version, 'package-lock.json');
  addCheck('package-lock root package version', packageLock.packages?.['']?.version, 'package-lock.json');
  addCheck(
    'package-lock desktop workspace version',
    packageLock.packages?.['apps/desktop']?.version,
    'package-lock.json'
  );
}

const desktopPackage = readJson('apps/desktop/package.json');
if (desktopPackage) {
  addCheck('desktop package version', desktopPackage.version, 'apps/desktop/package.json');
}

const tauriConfig = readJson('apps/desktop/src-tauri/tauri.conf.json');
if (tauriConfig) {
  addCheck('Tauri config version', tauriConfig.version, 'apps/desktop/src-tauri/tauri.conf.json');
}

const cargoToml = readText('Cargo.toml');
const cargoWorkspaceVersion = matchRequired(tomlSection(cargoToml, 'workspace.package', 'Cargo.toml'),
  tomlVersion, 'Cargo workspace package version', 'Cargo.toml');
if (cargoWorkspaceVersion !== undefined) {
  addCheck('Cargo workspace package version', cargoWorkspaceVersion, 'Cargo.toml');
}

const cargoMemberList = matchRequired(tomlSection(cargoToml, 'workspace', 'Cargo.toml'),
  /^\s*members\s*=\s*\[([^\]]*)\]/m, 'Cargo workspace member list', 'Cargo.toml');
const cargoMemberPaths = cargoMemberList?.replace(/#[^\r\n]*/g, '');
const cargoMembers = [...(cargoMemberPaths?.matchAll(/"([^"\r\n]+)"/g) ?? [])].map((match) => match[1]);
if (cargoMemberList !== undefined && cargoMembers.length === 0) {
  errors.push('Cargo workspace member list in Cargo.toml was empty');
}

const cargoLockText = readText('Cargo.lock');
const localCargoPackages = cargoLockText?.split(/^\[\[package\]\][ \t]*$/m).slice(1)
  .filter((entry) => !/^\s*source\s*=/m.test(entry));
for (const member of cargoMembers) {
  const manifestPath = `${member}/Cargo.toml`;
  const manifest = tomlSection(readText(manifestPath), 'package', manifestPath);
  if (manifest === undefined) continue;
  const name = matchRequired(manifest, tomlName, 'Cargo package name', manifestPath);
  const memberVersion = /^\s*version\.workspace\s*=\s*true(?:\s*(?:#.*)?$)/m.test(manifest)
    ? cargoWorkspaceVersion
    : matchRequired(manifest, tomlVersion, 'Cargo package version', manifestPath);
  addCheck('Cargo package version', memberVersion, manifestPath);

  if (name && localCargoPackages) {
    const matches = localCargoPackages.filter((entry) => entry.match(tomlName)?.[1] === name);
    if (matches.length !== 1) {
      errors.push(`Cargo.lock has ${matches.length} local packages named ${name}; expected 1`);
    } else {
      const version = matchRequired(matches[0], tomlVersion, `${name} version`, 'Cargo.lock');
      if (version !== undefined) addCheck(`${name} version`, version, 'Cargo.lock');
    }
  }
}

const appSvelte = readText('apps/desktop/src/App.svelte');
const aboutVersionMatches = [
  ...(appSvelte?.matchAll(/<dt>\s*\{tr\((['"])version\1\)\}\s*<\/dt>\s*<dd>([^<]+)<\/dd>/g) ?? []),
];
if (aboutVersionMatches.length === 0 || !/import\s*\{\s*version\s+as\s+appVersion\s*\}\s*from\s*['"]\.\.\/package\.json['"]/.test(appSvelte ?? '') ||
    aboutVersionMatches.some((match) => match[2].trim() !== '{appVersion}')) {
  errors.push('visible About version in apps/desktop/src/App.svelte must use appVersion from the desktop package.json');
} else {
  addCheck('visible About version', desktopPackage?.version, 'apps/desktop/src/App.svelte');
}

const expectedTag = expectedVersion ? `v${expectedVersion}` : undefined;
const args = process.argv.slice(2);
if (args.length > 0) {
  if (args.length !== 2 || args[0] !== '--tag' || !args[1]) {
    errors.push('usage: verify-version-consistency.mjs [--tag vX.Y.Z]');
  } else {
    addCheck('release tag', args[1], '--tag', expectedTag);
  }
}

const refTag = process.env.GITHUB_REF?.match(/^refs\/tags\/(.*)$/)?.[1];
if (process.env.GITHUB_REF_TYPE === 'tag' || refTag !== undefined) {
  if (process.env.GITHUB_REF_NAME !== undefined || refTag === undefined) {
    addCheck('release tag', process.env.GITHUB_REF_NAME, 'GITHUB_REF_NAME', expectedTag);
  }
  if (refTag !== undefined) addCheck('release tag', refTag, 'GITHUB_REF', expectedTag);
}

if (errors.length > 0) {
  console.error(`Version consistency failed; root package.json version is ${formatVersion(expectedVersion)}.`);
  for (const error of errors) {
    console.error(`- ${error}`);
  }
  process.exit(1);
}

console.log(`Version consistency passed: ${expectedVersion} across ${checks.length} surfaces`);
