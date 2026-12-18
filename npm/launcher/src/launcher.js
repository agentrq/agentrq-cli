// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import * as fs from 'node:fs'
import { constants } from 'node:os'
import { dirname, join } from 'node:path'

import { artifactFor } from './manifest.js'

/**
 * Runs one of the AgentRQ clients, the binary `name`, downloading it the
 * first time.
 *
 * Only the first time: from then on the binary keeps itself at the latest
 * release, so `npx -y @agentrq/<name>` stays current without this package
 * changing. The download is checked the way the binary checks its own
 * updates: a manifest signed with agentrqd's release key, then the file's
 * size and sha256.
 */

/** Where the latest release's manifest for `name` is published. */
export function manifestUrl(name) {
  return `https://github.com/agentrq/agentrq-cli/releases/latest/download/${name}.json`
}

/** The biggest build accepted. */
export const MAX_BINARY_BYTES = 256 * 1024 * 1024

/** This machine as release builds name it, Go style; null if none is built. */
export function platformName(platform, arch) {
  const os = { linux: 'linux', darwin: 'darwin', win32: 'windows' }[platform]
  const cpu = { x64: 'amd64', arm64: 'arm64' }[arch]
  return os && cpu ? `${os}/${cpu}` : null
}

/**
 * The binary's own cache directory, where it keeps its update check:
 * XDG_CACHE_HOME, then ~/Library/Caches on macOS, %LOCALAPPDATA% on Windows
 * and ~/.cache elsewhere, under `name`. Null when the environment names none.
 */
export function cacheDir(env, platform, name) {
  const home = env.HOME || null
  const own = {
    darwin: home && join(home, 'Library', 'Caches'),
    win32: env.LOCALAPPDATA || null,
  }
  const base = env.XDG_CACHE_HOME || (platform in own ? own[platform] : home && join(home, '.cache'))
  return base ? join(base, name) : null
}

/** Where the binary is installed in its cache directory. */
export function binaryPath(dir, platform, name) {
  return join(dir, 'bin', platform === 'win32' ? `${name}.exe` : name)
}

async function get(fetchFn, url, what) {
  let response
  try {
    response = await fetchFn(url, { redirect: 'follow' })
  } catch (err) {
    throw new Error(`cannot download ${what}: ${err.message}`)
  }
  if (!response.ok) throw new Error(`cannot download ${what}: HTTP ${response.status}`)
  return response
}

/**
 * Download, verify and install the latest build of `name` at `target`, and
 * return its version. It is written beside the target and renamed over it,
 * so whatever is at the target is a whole, verified build.
 */
export async function install({
  fetchFn,
  key,
  name,
  platform,
  target,
  manifest: from = manifestUrl(name),
  maxBytes = MAX_BINARY_BYTES,
}) {
  const manifest = await (await get(fetchFn, from, 'the latest release')).json().catch(() => {
    throw new Error('the release manifest is not valid JSON')
  })
  const artifact = artifactFor(manifest, key, platform)
  const bytes = Buffer.from(await (await get(fetchFn, artifact.url, artifact.url)).arrayBuffer())
  if (bytes.length > maxBytes) throw new Error('the download is larger than any build')
  if (artifact.size && artifact.size !== bytes.length) {
    throw new Error(`the download is not the build the release names: ${bytes.length} bytes, not ${artifact.size}`)
  }
  if (createHash('sha256').update(bytes).digest('hex') !== artifact.sha256) {
    throw new Error('the download is not the build the release names: its sha256 differs')
  }
  fs.mkdirSync(dirname(target), { recursive: true })
  const staged = join(dirname(target), `.${name}.${manifest.version}.${process.pid}.tmp`)
  try {
    fs.writeFileSync(staged, bytes, { mode: 0o755 })
    try {
      fs.renameSync(staged, target)
    } catch (err) {
      // Another run installed it first, and Windows will not replace a
      // binary that is running: theirs is as good as this one.
      if (!fs.existsSync(target)) throw err
    }
  } finally {
    fs.rmSync(staged, { force: true })
  }
  return manifest.version
}

/**
 * Run the binary `name` with `argv`, installing it first if it is not there,
 * and return its exit code. `manifest` is the release to install from, the
 * latest one unless given.
 */
export async function main({
  name,
  argv,
  key,
  manifest,
  env = process.env,
  platform = process.platform,
  arch = process.arch,
  fetchFn = globalThis.fetch,
  run = (binary, args) => spawnSync(binary, args, { stdio: 'inherit' }),
  stderr = process.stderr,
}) {
  try {
    const machine = platformName(platform, arch)
    if (!machine) throw new Error(`there is no build for ${platform}/${arch}`)
    const dir = cacheDir(env, platform, name)
    if (!dir) throw new Error('cannot find a cache directory: set HOME or XDG_CACHE_HOME')
    const binary = binaryPath(dir, platform, name)
    if (!fs.existsSync(binary)) {
      stderr.write(`${name}: installing the latest release for ${machine} in ${dirname(binary)}\n`)
      const version = await install({ fetchFn, key, name, platform: machine, target: binary, manifest })
      stderr.write(`${name}: installed ${version}\n`)
    }
    const result = run(binary, argv)
    if (result.error) {
      throw new Error(`cannot run ${binary}: ${result.error.message}. Delete it to install it again.`)
    }
    // Killed by a signal, it has no exit code: the shell's 128 + the signal.
    return result.status ?? 128 + (constants.signals[result.signal] ?? constants.signals.SIGTERM)
  } catch (err) {
    stderr.write(`${name}: ${err.message}\n`)
    return 1
  }
}
