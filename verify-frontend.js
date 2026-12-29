#!/usr/bin/env node
// Frontend verification for Vxray (zero external npm dependencies).
//
// Modes:
//   node verify-frontend.js [target-triple]   -> static security/module checks + embedded asset check
//   node verify-frontend.js --source-only     -> static checks only (used in CI before compiling)
//
// Static checks fail (exit 1) even when no Cargo build directory exists, so regressions
// in CSP hygiene, inline handlers, XSS escaping, WebView->Clash HTTP calls, or ES module
// import/export wiring can never slip through unnoticed.
//
// Embedded asset check compares every file under src/ (Brotli-decompressed, SHA-256 matched)
// against a real `tauri-codegen-assets` tree produced by `cargo build` / `tauri build`.
// Supports both classic `<pkg>-<hash>/out` and Cargo 1.101 `<pkg>/<hash>/out` layouts, and
// honors `CARGO_TARGET_DIR` (plus `--target-dir <path>` and `CARGO_BUILD_TARGET`).

'use strict';

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const zlib = require('zlib');
const vm = require('vm');
const { spawnSync } = require('child_process');

const repo = __dirname;
const srcDir = path.join(repo, 'src');

const argv = process.argv.slice(2);
const sourceOnly = argv.includes('--source-only');
let targetDirArg = process.env.CARGO_TARGET_DIR || null;
let tripleArg = '';
for (let i = 0; i < argv.length; i++) {
  if (argv[i] === '--target-dir') targetDirArg = argv[++i];
  else if (!argv[i].startsWith('--')) tripleArg = argv[i];
}

const failures = [];
const passes = [];
function ok(msg) { passes.push(msg); console.log('  PASS ' + msg); }
function fail(msg) { failures.push(msg); console.error('  FAIL ' + msg); }

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function walk(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name.startsWith('.')) continue;
    const p = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(p));
    else out.push(p);
  }
  return out.sort();
}

console.log('== Frontend static source checks ==');

const indexHtml = fs.readFileSync(path.join(srcDir, 'index.html'), 'utf8');
const allFrontendJsFiles = walk(srcDir).filter(f => f.endsWith('.js'));
const moduleFiles = walk(path.join(srcDir, 'js')).filter(f => f.endsWith('.js'));

// 1. index.html: zero inline <script> bodies and zero inline on* handler attributes.
{
  const scriptTags = [...indexHtml.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
  const inlineBodies = scriptTags.filter(m => m[2].trim().length > 0);
  const inlineWithoutSrc = scriptTags.filter(m => !/\bsrc\s*=\s*["'][^"']+["']/.test(m[1]));
  if (inlineBodies.length === 0 && inlineWithoutSrc.length === 0 && scriptTags.length > 0) {
    ok(`index.html has ${scriptTags.length} external scripts, zero inline <script> bodies`);
  } else {
    fail(`index.html has ${inlineBodies.length} inline script bodies / ${inlineWithoutSrc.length} without src`);
  }
  const inlineHandlers = indexHtml.match(/\son[a-z]+\s*=\s*["']/gi) || [];
  if (inlineHandlers.length === 0) ok('index.html has zero inline on*= handler attributes');
  else fail(`index.html has ${inlineHandlers.length} inline on*= handlers`);
  if (!fs.existsSync(path.join(srcDir, 'preload.js')) || !indexHtml.includes('src="preload.js"')) {
    fail('preload.js missing or not referenced in index.html');
  } else {
    ok('preload.js referenced in <head>');
  }
  if (indexHtml.includes('type="module" src="js/main.js"') && !indexHtml.includes('src="app.js"')) {
    ok('module entry js/main.js loaded and legacy app.js not referenced');
  } else {
    fail('js/main.js module entry missing or legacy app.js still referenced');
  }
  if (fs.existsSync(path.join(srcDir, 'app.js'))) {
    fail('legacy monolith src/app.js still present alongside src/js/ modules');
  }
}

// 2. JS hygiene: no inline handler strings, no eval / new Function, no direct Clash API HTTP from WebView.
{
  let handlerHits = [];
  let evalHits = [];
  let clashHits = [];
  const stripComments = c => c.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  for (const f of allFrontendJsFiles) {
    const code = stripComments(fs.readFileSync(f, 'utf8'));
    const rel = path.relative(srcDir, f);
    if (/\bon(?:click|change|input|keydown|keyup)\s*=/.test(code)) handlerHits.push(rel);
    if (/\beval\s*\(|\bnew\s+Function\s*\(/.test(code)) evalHits.push(rel);
    if (/127\.0\.0\.1:9090|localhost:9090/.test(code)) clashHits.push(rel);
  }
  if (!handlerHits.length) ok('zero inline onclick=/onchange=/oninput= strings in frontend JS');
  else fail('inline handler strings found in: ' + handlerHits.join(', '));
  if (!evalHits.length) ok('zero eval( / new Function( in frontend JS');
  else fail('eval/new Function found in: ' + evalHits.join(', '));
  if (!clashHits.length) ok('zero direct WebView HTTP calls to 127.0.0.1:9090 / localhost:9090');
  else fail('direct Clash API port reference found in: ' + clashHits.join(', '));
}

// 3. Exactly one escapeHtml definition escaping all six characters & < > " ' `.
{
  let defs = 0;
  let fullEscapeOk = false;
  for (const f of allFrontendJsFiles) {
    const code = fs.readFileSync(f, 'utf8');
    const m = code.match(/function\s+escapeHtml\s*\([^)]*\)\s*\{[\s\S]{0,500}?\}/g);
    if (m) {
      defs += m.length;
      for (const body of m) {
        if (/&amp;/.test(body) && /&lt;/.test(body) && /&gt;/.test(body) &&
            /&quot;/.test(body) && /&#39;/.test(body) && /&#96;/.test(body) &&
            /\[&<>"'`\]/.test(body)) {
          fullEscapeOk = true;
        }
      }
    }
  }
  if (defs === 1 && fullEscapeOk) ok('single escapeHtml definition escaping & < > " \' `');
  else fail(`escapeHtml check failed (definitions=${defs}, fullEscape=${fullEscapeOk})`);
}

// 4. Strict CSP in tauri.conf.json.
{
  const tauriConf = JSON.parse(fs.readFileSync(path.join(repo, 'src-tauri', 'tauri.conf.json'), 'utf8'));
  const csp = tauriConf.app && tauriConf.app.security && tauriConf.app.security.csp || '';
  const scriptSrc = (csp.match(/script-src\s+([^;]+)/) || [])[1] || '';
  if (scriptSrc.includes("'self'") && !scriptSrc.includes('unsafe-inline') && !scriptSrc.includes('unsafe-eval')) {
    ok("CSP script-src is strict ('self' only, no unsafe-inline/unsafe-eval)");
  } else {
    fail('CSP script-src is too permissive: ' + scriptSrc);
  }
}

// 5. Every ES module parses and its relative import/export graph is consistent.
{
  const moduleExports = new Map();
  const moduleImports = new Map();
  for (const f of moduleFiles) {
    const code = fs.readFileSync(f, 'utf8');
    const chk = spawnSync(process.execPath, ['--input-type=module', '--check'], { input: code, encoding: 'utf8' });
    if (chk.status !== 0) {
      fail(`ES module syntax error in ${path.basename(f)}: ${(chk.stderr || '').trim().split('\n')[0]}`);
    }
    const exp = new Set();
    for (const m of code.matchAll(/export\s+(?:async\s+)?function\s+([A-Za-z_$][\w$]*)/g)) exp.add(m[1]);
    for (const m of code.matchAll(/export\s+(?:const|let|var|class)\s+([A-Za-z_$][\w$]*)/g)) exp.add(m[1]);
    for (const m of code.matchAll(/export\s+(?:const|let|var)\s*\{([^}]*)\}/g)) {
      for (const part of m[1].split(',')) {
        const id = part.trim().split(/\s+as\s+/).pop();
        if (/^[A-Za-z_$][\w$]*$/.test(id)) exp.add(id);
      }
    }
    for (const m of code.matchAll(/export\s*\{([^}]*)\}(?:\s*from\s*['"][^'"]+['"])?/g)) {
      for (const part of m[1].split(',')) {
        const id = part.trim().split(/\s+as\s+/).pop();
        if (/^[A-Za-z_$][\w$]*$/.test(id)) exp.add(id);
      }
    }
    moduleExports.set(f, exp);

    const imps = [];
    for (const m of code.matchAll(/import\s+([\s\S]*?)\s+from\s+['"]([^'"]+)['"]/g)) {
      const clause = m[1];
      const spec = m[2];
      const named = clause.match(/\{([^}]*)\}/);
      const names = [];
      if (named) {
        for (const part of named[1].split(',')) {
          const n = part.trim().split(/\s+as\s+/)[0];
          if (/^[A-Za-z_$][\w$]*$/.test(n)) names.push(n);
        }
      }
      imps.push({ spec, names });
    }
    for (const m of code.matchAll(/import\s+['"]([^'"]+)['"]/g)) imps.push({ spec: m[1], names: [] });
    moduleImports.set(f, imps);
  }
  let graphErrors = 0;
  for (const [f, imps] of moduleImports) {
    for (const imp of imps) {
      if (!imp.spec.startsWith('.')) continue;
      const target = path.resolve(path.dirname(f), imp.spec);
      if (!fs.existsSync(target)) {
        fail(`${path.basename(f)} imports non-existent module ${imp.spec}`);
        graphErrors++;
        continue;
      }
      for (const name of imp.names) {
        if (!moduleExports.get(target).has(name)) {
          fail(`${path.basename(f)} imports '${name}' from ${imp.spec} which is not exported`);
          graphErrors++;
        }
      }
    }
  }
  if (graphErrors === 0) ok(`${moduleFiles.length} ES modules parse cleanly with consistent named imports/exports`);
}

// 6. i18n completeness: all entries translated in all 5 languages, all literal t('...') keys exist.
{
  const ctx = vm.createContext({ window: {} });
  const strings = vm.runInContext(
    fs.readFileSync(path.join(srcDir, 'i18n-strings.js'), 'utf8') + '\n;I18N_STRINGS;',
    ctx
  );
  const langs = ['en', 'fa', 'ru', 'zh', 'tr'];
  const keys = Object.keys(strings);
  let missingLang = 0;
  for (const k of keys) {
    for (const l of langs) {
      if (typeof strings[k][l] !== 'string' || !strings[k][l]) missingLang++;
    }
  }
  const missingKeys = new Set();
  for (const f of moduleFiles) {
    const code = fs.readFileSync(f, 'utf8');
    for (const m of code.matchAll(/\bt\(\s*['"]([^'"]+)['"]/g)) {
      if (!strings[m[1]] && !m[1].endsWith('.') && !m[1].endsWith('_')) missingKeys.add(`${m[1]} (${path.basename(f)})`);
    }
  }
  if (keys.length > 0 && missingLang === 0) ok(`all ${keys.length} i18n string entries have complete en/fa/ru/zh/tr translations`);
  else fail(`i18n missing translations count: ${missingLang}`);
  if (missingKeys.size === 0) ok('every literal t() key in src/js modules resolves in i18n-strings.js');
  else fail('unresolved t() keys: ' + [...missingKeys].join(', '));
}

if (sourceOnly) {
  console.log(`\nSource-only summary: ${passes.length} checks passed, ${failures.length} failed.`);
  process.exitCode = failures.length ? 1 : 0;
  return;
}

// Embedded asset verification.
console.log('\n== Embedded frontend asset verification ==');

const htmlExpected = fs.readFileSync(path.join(srcDir, 'index.html'), 'utf8');
const nonHtmlExpected = walk(srcDir)
  .filter(f => !f.endsWith('.html'))
  .map(f => ({ rel: path.relative(srcDir, f).replace(/\\/g, '/'), hash: sha256(fs.readFileSync(f)) }));
const byHash = new Map();
for (const item of nonHtmlExpected) {
  if (!byHash.has(item.hash)) byHash.set(item.hash, []);
  byHash.get(item.hash).push(item.rel);
}

function verifyHtmlContent(rawHtml) {
  // Must reference the exact module entry and external preload script from source.
  const srcScripts = [...htmlExpected.matchAll(/<script\b[^>]*src=["']([^"']+)["'][^>]*>/gi)].map(m => m[1]);
  for (const srcRel of srcScripts) {
    const re = new RegExp('<script\\b[^>]*src=["\']' + srcRel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + '["\']');
    if (!re.test(rawHtml)) return false;
  }
  if (/<script\b(?![^>]*\bsrc=)[^>]*>\s*[^\s<]/i.test(rawHtml)) return false;
  if (/\son[a-z]+\s*=\s*["']/i.test(rawHtml)) return false;
  // New UI control IDs added in this upgrade must be present (guards against stale trees).
  for (const marker of ['id="btn-connect-fastest"', 'id="select-ipv6-mode"', 'id="core-logs-viewer"', 'data-action="']) {
    if (!rawHtml.includes(marker)) return false;
  }
  return true;
}

const targetBases = [];
if (targetDirArg) {
  targetBases.push(path.resolve(targetDirArg));
} else {
  targetBases.push(path.join(repo, 'src-tauri', 'target'));
}

const triples = [...new Set([
  tripleArg,
  process.env.CARGO_BUILD_TARGET || '',
  'x86_64-pc-windows-msvc',
  'x86_64-pc-windows-gnu',
  'i686-pc-windows-msvc',
].filter(Boolean))];

const candidateAssetDirs = [];
function collectBuildDir(buildDir) {
  let entries = [];
  try { entries = fs.readdirSync(buildDir, { withFileTypes: true }); } catch (_) { return; }
  for (const e of entries) {
    if (!e.isDirectory() || !e.name.startsWith('vxray-rust')) continue;
    const sub = path.join(buildDir, e.name);
    // Classic layout: vxray-rust-<hash>/out/tauri-codegen-assets
    const classicOut = path.join(sub, 'out', 'tauri-codegen-assets');
    if (fs.existsSync(classicOut)) candidateAssetDirs.push(classicOut);
    // Cargo 1.101 layout: vxray-rust/<hash>/out/tauri-codegen-assets
    for (const inner of walkHashDirs(sub)) candidateAssetDirs.push(inner);
  }
}
function walkHashDirs(parent) {
  const out = [];
  let subs = [];
  try { subs = fs.readdirSync(parent, { withFileTypes: true }); } catch (_) { return out; }
  for (const s of subs) {
    if (!s.isDirectory() || s.name === 'out') continue;
    const p = path.join(parent, s.name, 'out', 'tauri-codegen-assets');
    if (fs.existsSync(p)) out.push(p);
  }
  return out;
}

for (const base of targetBases) {
  collectBuildDir(path.join(base, 'release', 'build'));
  collectBuildDir(path.join(base, 'debug', 'build'));
  for (const t of triples) {
    collectBuildDir(path.join(base, t, 'release', 'build'));
    collectBuildDir(path.join(base, t, 'debug', 'build'));
  }
}

// Deduplicate and sort newest-first by mtime.
const uniqueDirs = [...new Set(candidateAssetDirs)].map(d => {
  let mtime = 0;
  try { mtime = fs.statSync(d).mtimeMs; } catch (_) {}
  return { d, mtime };
}).sort((a, b) => b.mtime - a.mtime).map(x => x.d);

if (uniqueDirs.length === 0) {
  if (targetDirArg || tripleArg) {
    console.error('No tauri-codegen-assets directory found under target roots; run a build first or use --source-only.');
    process.exit(1);
  }
  console.log('No local build output found; static checks completed (run cargo build / tauri build to verify embedded assets).');
  process.exit(failures.length ? 1 : 0);
}

const wantedCount = nonHtmlExpected.length;
let best = { dir: null, matched: 0, missing: nonHtmlExpected.map(e => e.rel) };
let liveDir = null;

for (const dir of uniqueDirs) {
  let files;
  try { files = fs.readdirSync(dir); } catch (_) { continue; }
  const foundHashes = new Set();
  let htmlOk = false;
  for (const fname of files) {
    const fp = path.join(dir, fname);
    let stat;
    try { stat = fs.statSync(fp); } catch (_) { continue; }
    if (!stat.isFile()) continue;
    const rawCompressed = fs.readFileSync(fp);
    let raw = null;
    try { raw = zlib.brotliDecompressSync(rawCompressed); } catch (_) { raw = rawCompressed; }
    if (fname.endsWith('.html')) {
      if (verifyHtmlContent(raw.toString('utf8'))) htmlOk = true;
      continue;
    }
    const h = sha256(raw);
    if (byHash.has(h)) foundHashes.add(h);
  }
  let matched = 0;
  const missing = [];
  for (const item of nonHtmlExpected) {
    if (foundHashes.has(item.hash)) matched++;
    else missing.push(item.rel);
  }
  console.log(`  candidate ${dir}: ${matched}/${wantedCount} non-HTML files byte-identical, index.html structural match=${htmlOk}`);
  if (matched > best.matched || (matched === best.matched && missing.length < best.missing.length)) {
    best = { dir, matched, missing };
  }
  if (matched === wantedCount && htmlOk) {
    liveDir = dir;
    break;
  }
}

if (liveDir) {
  ok(`embedded tree ${liveDir} contains all ${wantedCount} non-HTML src/ files byte-identically and current index.html`);
} else {
  fail(`no asset tree matches current src/ (${best.matched}/${wantedCount} non-HTML); best=${best.dir}\n` +
    `       missing or stale: ${best.missing.join(', ')}`);
}

console.log(`\nSummary: ${passes.length} checks passed, ${failures.length} failed.`);
process.exitCode = failures.length ? 1 : 0;
