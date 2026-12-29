#!/usr/bin/env node
// Single source of truth for bundled Sing-box / Xray core versions.
// - `require('./scripts/core-versions').versions` exposes pinned versions to build scripts.
// - `node scripts/core-versions.js --dir bin --ext .exe` verifies staged binaries report
//   the exact pinned versions (exits 1 on mismatch or missing binary).
const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');

const versions = JSON.parse(
  fs.readFileSync(path.join(__dirname, 'core-versions.json'), 'utf8')
);

function parseArgs(argv) {
  const out = { dir: null, ext: process.platform === 'win32' ? '.exe' : '' };
  for (let i = 2; i < argv.length; i++) {
    if (argv[i] === '--dir') out.dir = argv[++i];
    else if (argv[i] === '--ext') out.ext = argv[++i];
  }
  return out;
}

function verifyDir(dir, ext) {
  const checks = [
    { bin: `sing-box${ext}`, args: ['version'], pinned: versions.singBox, label: 'sing-box' },
    { bin: `xray${ext}`, args: ['version'], pinned: versions.xray, label: 'xray' },
  ];
  let failed = false;
  for (const c of checks) {
    const p = path.join(dir, c.bin);
    if (!fs.existsSync(p)) {
      console.error(`[core-versions] missing ${p}`);
      failed = true;
      continue;
    }
    const res = spawnSync(p, c.args, { encoding: 'utf8' });
    const firstLine = ((res.stdout || '') + '\n' + (res.stderr || '')).trim().split(/\r?\n/)[0] || '';
    if (res.status !== 0 || !firstLine.includes(c.pinned)) {
      console.error(`[core-versions] ${p} expected ${c.label} ${c.pinned}, got: "${firstLine}"`);
      failed = true;
    } else {
      console.log(`[core-versions] ok: ${c.bin} = ${c.pinned}`);
    }
  }
  if (failed) process.exit(1);
}

module.exports = { versions };

if (require.main === module) {
  const args = parseArgs(process.argv);
  if (args.dir) {
    verifyDir(path.resolve(args.dir), args.ext);
  } else {
    console.log(JSON.stringify(versions));
  }
}
