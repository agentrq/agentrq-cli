// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import * as fs from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'

import { binaryPath, cacheDir, install, main, manifestUrl, platformName } from '../src/launcher.js'
import { keys, signed } from './release.js'

const BUILD = Buffer.from('#!/bin/sh\necho a build\n')
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')

/** A release of `name`: its manifest signed with a key of its own, and the build. */
function release({ name = 'agentrq-ws', size = BUILD.length, digest = sha(BUILD), bytes = BUILD, from = manifestUrl(name) } = {}) {
  const { privateKey, hex } = keys()
  const build = `https://dl.test/${name}_linux_amd64`
  const manifest = signed({ version: '2.0.0', artifacts: { 'linux/amd64': { url: build, sha256: digest, size } } }, privateKey)
  const responses = {
    [from]: { ok: true, status: 200, json: async () => manifest },
    [build]: { ok: true, status: 200, arrayBuffer: async () => bytes },
  }
  const fetched = []
  const fetchFn = async (url) => {
    fetched.push(url)
    return responses[url]
  }
  return { hex, fetchFn, fetched, responses, build }
}

function tempDir(t) {
  const dir = fs.mkdtempSync(join(tmpdir(), 'agentrq-launcher-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  return dir
}

function recorder() {
  const lines = []
  return { lines, write: (line) => lines.push(line) }
}

test('each client updates from its own manifest in agentrq-cli’s latest release', () => {
  assert.equal(manifestUrl('agentrq-ws'), 'https://github.com/agentrq/agentrq-cli/releases/latest/download/agentrq-ws.json')
  assert.equal(manifestUrl('agentrq-core'), 'https://github.com/agentrq/agentrq-cli/releases/latest/download/agentrq-core.json')
})

test('names this machine the way release builds are named', () => {
  assert.equal(platformName('linux', 'x64'), 'linux/amd64')
  assert.equal(platformName('darwin', 'arm64'), 'darwin/arm64')
  assert.equal(platformName('win32', 'arm64'), 'windows/arm64')
  assert.equal(platformName('freebsd', 'x64'), null)
  assert.equal(platformName('linux', 'ia32'), null)
})

// The same folder the binary keeps its update check in, platform by platform.
test('installs into the binary’s own cache folder', () => {
  for (const name of ['agentrq-ws', 'agentrq-core']) {
    assert.equal(cacheDir({ XDG_CACHE_HOME: '/xdg', HOME: '/h' }, 'darwin', name), join('/xdg', name))
    assert.equal(cacheDir({ XDG_CACHE_HOME: '', HOME: '/h' }, 'linux', name), join('/h', '.cache', name))
    assert.equal(cacheDir({ HOME: '/h' }, 'darwin', name), join('/h', 'Library', 'Caches', name))
    assert.equal(cacheDir({ LOCALAPPDATA: 'C:\\L', HOME: '/h' }, 'win32', name), join('C:\\L', name))
    assert.equal(cacheDir({ HOME: '/h' }, 'win32', name), null)
    assert.equal(cacheDir({}, 'darwin', name), null)
    assert.equal(cacheDir({}, 'linux', name), null)
    assert.equal(binaryPath('/c', 'win32', name), join('/c', 'bin', `${name}.exe`))
    assert.equal(binaryPath('/c', 'linux', name), join('/c', 'bin', name))
  }
})

test('installs a verified build, whole, and says which', async (t) => {
  for (const name of ['agentrq-ws', 'agentrq-core']) {
    const dir = tempDir(t)
    const { hex, fetchFn, fetched, build } = release({ name })
    const target = join(dir, 'bin', name)
    assert.equal(await install({ fetchFn, key: hex, name, platform: 'linux/amd64', target }), '2.0.0')
    assert.deepEqual(fs.readFileSync(target), BUILD)
    if (process.platform !== 'win32') assert.equal(fs.statSync(target).mode & 0o777, 0o755)
    assert.deepEqual(fetched, [manifestUrl(name), build])
    assert.deepEqual(fs.readdirSync(join(dir, 'bin')), [name])
  }
})

// What the release workflow does before it publishes the package: install
// the release just made, not the latest one, which GitHub may not have
// caught up with yet.
test('installs from a release it is given', async (t) => {
  const from = 'https://github.com/agentrq/agentrq-cli/releases/download/v2.0.0/agentrq-core.json'
  const r = release({ name: 'agentrq-core', from })
  const target = join(tempDir(t), 'agentrq-core')
  assert.equal(
    await install({ fetchFn: r.fetchFn, key: r.hex, name: 'agentrq-core', platform: 'linux/amd64', target, manifest: from }),
    '2.0.0',
  )
  assert.deepEqual(r.fetched, [from, r.build])
})

test('refuses a download that is not the build the release names, and installs nothing', async (t) => {
  const dir = tempDir(t)
  const target = join(dir, 'bin', 'agentrq-ws')
  const attempt = (r, more = {}) =>
    install({ fetchFn: r.fetchFn, key: r.hex, name: 'agentrq-ws', platform: 'linux/amd64', target, ...more })

  await assert.rejects(attempt(release({ size: 3 })), /download is not the build the release names: 23 bytes, not 3/)
  await assert.rejects(attempt(release({ digest: sha(Buffer.from('other')) })), /its sha256 differs/)
  await assert.rejects(attempt(release({ size: 0, digest: sha(Buffer.from('other')) })), /its sha256 differs/)
  await assert.rejects(attempt(release(), { maxBytes: 10 }), /larger than any build/)
  await assert.rejects(attempt(release(), { key: keys().hex }), /signature does not verify/)
  await assert.rejects(attempt(release(), { platform: 'darwin/arm64' }), /nothing for this platform/)
  assert.equal(fs.existsSync(target), false)
})

test('says what went wrong with a download', async (t) => {
  const target = join(tempDir(t), 'agentrq-ws')
  const name = 'agentrq-ws'
  const offline = async () => {
    throw new Error('getaddrinfo ENOTFOUND github.com')
  }
  await assert.rejects(install({ fetchFn: offline, key: 'k', name, platform: 'linux/amd64', target }), {
    message: 'cannot download the latest release: getaddrinfo ENOTFOUND github.com',
  })

  const r = release()
  r.responses[manifestUrl(name)] = { ok: false, status: 404 }
  await assert.rejects(install({ fetchFn: r.fetchFn, key: r.hex, name, platform: 'linux/amd64', target }), {
    message: 'cannot download the latest release: HTTP 404',
  })
  r.responses[manifestUrl(name)] = { ok: true, status: 200, json: async () => JSON.parse('<html>') }
  await assert.rejects(install({ fetchFn: r.fetchFn, key: r.hex, name, platform: 'linux/amd64', target }), {
    message: 'the release manifest is not valid JSON',
  })

  const build = release()
  build.responses[build.build] = { ok: false, status: 503 }
  await assert.rejects(install({ fetchFn: build.fetchFn, key: build.hex, name, platform: 'linux/amd64', target }), {
    message: 'cannot download https://dl.test/agentrq-ws_linux_amd64: HTTP 503',
  })
})

// Two first runs at once: the second finds the first's build in place.
test('a build already in place when it renames is kept', async (t) => {
  const dir = tempDir(t)
  const target = join(dir, 'agentrq-ws')
  fs.mkdirSync(join(target, 'in-use'), { recursive: true })
  const r = release()
  const name = 'agentrq-ws'
  assert.equal(await install({ fetchFn: r.fetchFn, key: r.hex, name, platform: 'linux/amd64', target }), '2.0.0')
  assert.deepEqual(fs.readdirSync(dir), ['agentrq-ws'])

  const nowhere = join(dir, 'x'.repeat(300))
  await assert.rejects(install({ fetchFn: r.fetchFn, key: r.hex, name, platform: 'linux/amd64', target: nowhere }), /ENAMETOOLONG/)
  assert.deepEqual(fs.readdirSync(dir), ['agentrq-ws'])
})

test('runs the installed build with the arguments, passing its exit code on', async (t) => {
  const home = tempDir(t)
  const binary = join(home, '.cache', 'agentrq-core', 'bin', 'agentrq-core')
  fs.mkdirSync(join(binary, '..'), { recursive: true })
  fs.writeFileSync(binary, BUILD)
  const ran = []
  const stderr = recorder()
  const code = await main({
    name: 'agentrq-core',
    argv: ['task', 'list-all'],
    env: { HOME: home },
    platform: 'linux',
    arch: 'x64',
    fetchFn: () => assert.fail('nothing is downloaded when the build is there'),
    run: (path, args) => {
      ran.push([path, args])
      return { status: 3 }
    },
    stderr,
  })
  assert.equal(code, 3)
  assert.deepEqual(ran, [[binary, ['task', 'list-all']]])
  assert.deepEqual(stderr.lines, [])
})

test('installs the build on the first run, then runs it', async (t) => {
  for (const name of ['agentrq-ws', 'agentrq-core']) {
    const home = tempDir(t)
    const r = release({ name })
    const stderr = recorder()
    const ran = []
    const code = await main({
      name,
      argv: ['--version'],
      key: r.hex,
      env: { XDG_CACHE_HOME: home },
      platform: 'linux',
      arch: 'x64',
      fetchFn: r.fetchFn,
      run: (path, args) => {
        ran.push([path, args])
        return { status: 0 }
      },
      stderr,
    })
    const binary = join(home, name, 'bin', name)
    assert.equal(code, 0)
    assert.deepEqual(ran, [[binary, ['--version']]])
    assert.deepEqual(stderr.lines, [
      `${name}: installing the latest release for linux/amd64 in ${join(home, name, 'bin')}\n`,
      `${name}: installed 2.0.0\n`,
    ])
  }
})

test('a run killed by a signal exits as the shell reports it', async (t) => {
  const home = tempDir(t)
  fs.mkdirSync(join(home, 'agentrq-ws', 'bin'), { recursive: true })
  fs.writeFileSync(join(home, 'agentrq-ws', 'bin', 'agentrq-ws'), BUILD)
  const exit = (result) =>
    main({
      name: 'agentrq-ws',
      argv: [],
      env: { XDG_CACHE_HOME: home },
      platform: 'linux',
      arch: 'arm64',
      run: () => result,
      stderr: recorder(),
    })
  assert.equal(await exit({ status: null, signal: 'SIGINT' }), 130)
  assert.equal(await exit({ status: null, signal: 'SIGKILL' }), 137)
  assert.equal(await exit({ status: null, signal: null }), 143)
})

test('every failure is one line on stderr and exit 1', async (t) => {
  const home = tempDir(t)
  const failing = async (options) => {
    const stderr = recorder()
    const code = await main({ name: 'agentrq-core', argv: [], env: { HOME: home }, platform: 'linux', arch: 'x64', stderr, ...options })
    return [code, stderr.lines.at(-1)]
  }
  assert.deepEqual(await failing({ arch: 'ia32' }), [1, 'agentrq-core: there is no build for linux/ia32\n'])
  assert.deepEqual(await failing({ env: {} }), [1, 'agentrq-core: cannot find a cache directory: set HOME or XDG_CACHE_HOME\n'])
  assert.deepEqual(await failing({ key: '', fetchFn: release({ name: 'agentrq-core' }).fetchFn }), [
    1,
    'agentrq-core: this package has no release key and cannot verify a release\n',
  ])

  const binary = join(home, '.cache', 'agentrq-core', 'bin', 'agentrq-core')
  fs.mkdirSync(join(binary, '..'), { recursive: true })
  fs.writeFileSync(binary, 'not a build')
  assert.deepEqual(await failing({ run: () => ({ error: new Error('spawn EACCES') }) }), [
    1,
    `agentrq-core: cannot run ${binary}: spawn EACCES. Delete it to install it again.\n`,
  ])
})

test('runs the build itself, its output straight to the terminal', { skip: process.platform === 'win32' }, async (t) => {
  const home = tempDir(t)
  const binary = join(home, 'agentrq-ws', 'bin', 'agentrq-ws')
  fs.mkdirSync(join(binary, '..'), { recursive: true })
  fs.writeFileSync(binary, '#!/bin/sh\n[ "$1" = next ] && exit 7\n', { mode: 0o755 })
  assert.equal(await main({ name: 'agentrq-ws', argv: ['next'], env: { XDG_CACHE_HOME: home }, stderr: recorder() }), 7)
})

// The two packages' entry points are the same file, reading the binary's name
// and the release key from their own package.json.
test('each package runs its own binary with its own key', async () => {
  for (const name of ['agentrq-ws', 'agentrq-core']) {
    const root = new URL(`../../${name}/`, import.meta.url)
    const pkg = JSON.parse(fs.readFileSync(new URL('package.json', root)))
    assert.equal(pkg.name, `@agentrq/${name}`)
    assert.deepEqual(pkg.bin, { [name]: `bin/${name}.js` })
    assert.deepEqual(pkg.agentrq, { binary: name, releaseKey: '' })
    assert.equal(
      fs.readFileSync(new URL(`bin/${name}.js`, root), 'utf8'),
      fs.readFileSync(new URL('../bin/launch.js', import.meta.url), 'utf8'),
    )
  }
})
