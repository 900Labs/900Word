import { createHash } from 'node:crypto';
import { lstatSync, readFileSync, readdirSync } from 'node:fs';
import { join, resolve, sep } from 'node:path';

// Review these pins against vendor/README.md when changing Cargo's path patches.
const pins = {
  glib: {
    version: '0.18.5',
    advisory: 'RUSTSEC-2024-0429',
    upstreamSha256: '233daaf6e83ae6a12a52055f568f9d7cf4671dabb78ff9560ab6da230ce00ee5',
    treeSha256: 'bbf3b28f6b2bc5af73c6d1ada8db5f9a8bef6de373c2aad53185a25446596cb6'
  },
  tao: {
    version: '0.35.3',
    advisory: 'RUSTSEC-2026-0717',
    upstreamSha256: 'd1c93047acf68669466a34690ac58cca7010bd1b201e1ec86f1fd0a75d3dd4a9',
    treeSha256: 'f54d87439d0738a8cd1a31b97756ca00a684caacd6ca73afffcdc26a2edc8811'
  }
};

function treeSha256(root) {
  const tree = createHash('sha256');
  if (!lstatSync(root).isDirectory()) throw new Error('Expected a backport directory');
  const files = [];
  for (const entry of readdirSync(root, { recursive: true, withFileTypes: true })) {
    if (entry.isDirectory()) continue;
    if (!entry.isFile()) throw new Error('Unexpected non-file in backport');
    files.push(join(entry.parentPath, entry.name).slice(root.length + 1).split(sep).join('/'));
  }
  for (const file of files.sort()) {
    const hash = createHash('sha256').update(readFileSync(join(root, file))).digest('hex');
    tree.update(file + '\0' + hash + '\n');
  }
  return tree.digest('hex');
}

export function verifyBackports(metadata) {
  const verified = new Map();
  for (const [name, { version, ...backport }] of Object.entries(pins)) {
    const matches = metadata.packages.filter(pkg => pkg.name === name);
    const [pkg] = matches;
    const source = 'vendor/' + name;
    const root = resolve(metadata.workspace_root, source);
    if (matches.length !== 1 || pkg.source !== null || pkg.version !== version ||
        metadata.workspace_members.includes(pkg.id) || pkg.manifest_path !== join(root, 'Cargo.toml')) {
      throw new Error('Expected one locked local backport for ' + name);
    }
    const digest = treeSha256(root);
    if (digest !== backport.treeSha256) throw new Error('Unexpected ' + name + ' tree SHA-256 ' + digest);
    verified.set(pkg.id, { source, backport });
  }
  return verified;
}
