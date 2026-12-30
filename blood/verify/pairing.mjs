// Node 24: node blood/verify/pairing.mjs <path-to-Loki-Blood.exe>
// Functional test only. No existing profile, real model, GPU or OS settings.
import { spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { once } from 'node:events'
import { lstat, mkdir, mkdtemp, readFile, readdir, realpath, rm, stat } from 'node:fs/promises'
import { createServer as httpServer } from 'node:http'
import { createServer as tcpServer } from 'node:net'
import { basename, dirname, join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { DatabaseSync } from 'node:sqlite'
import { setTimeout as pause } from 'node:timers/promises'

const address = '127.0.0.1'
const model = 'synthetic-pairing'
const bootstrap = 'pairing-fixture-local-bootstrap' // Not an issued device credential.
const identities = []
let sequence = 0

function check(condition, explanation) {
  if (!condition) throw new Error(explanation)
}

// Deadlock guards only. Event absence is proven by ordered reply barriers.
async function bounded(promise, label) {
  let timer
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(label + ' did not complete')), 15000)
    })])
  } finally {
    clearTimeout(timer)
  }
}

function privateFree(text, label) {
  check(!text.includes(bootstrap) && !/loki_[a-f0-9]{64}|token_hash/i.test(text), label + ' exposed a credential')
  for (const device of identities) check(!text.includes(device.hash), label + ' exposed a token digest')
}

function parse(raw, label) {
  let frame
  try { frame = JSON.parse(raw) } catch { throw new Error(label + ' returned invalid JSON') }
  check(frame?.v === 1 && typeof frame.type === 'string', label + ' returned an invalid envelope')
  return frame
}

function request(type, data) {
  return { v: 1, type, request_id: 'pairing-' + (++sequence), data }
}

function expect(frame, req, expected, label) {
  check(frame.request_id === req.request_id, label + ' request ID mismatch')
  const actual = frame.type === 'error' ? frame.data?.code : frame.type
  check(actual === expected && (expected !== 'forbidden' && expected !== 'unauthorized' &&
    expected !== 'not_found' || frame.type === 'error'),
  label + ' ' + req.type + ' expected ' + expected + ', got ' + actual)
  return frame.data
}

async function bind(server) {
  server.listen({ host: address, port: 0, exclusive: true })
  await once(server, 'listening')
  const bound = server.address()
  check(bound.address === address && bound.port >= 1024, 'expected ephemeral IPv4 loopback')
  return bound.port
}

async function closeServer(server) {
  if (!server.listening) return
  const closed = once(server, 'close')
  server.close()
  server.closeAllConnections?.()
  await bounded(closed, 'test listener shutdown')
}

function fixtureModel() {
  const fixture = { calls: [], failure: null }
  fixture.server = httpServer(async (req, res) => {
    try {
      check(req.socket.remoteAddress === address && req.method === 'POST' &&
        req.url === '/v1/chat/completions' && !req.headers.authorization && !req.headers['x-api-key'],
      'unexpected synthetic model request')
      let raw = ''
      req.setEncoding('utf8')
      for await (const chunk of req) {
        raw += chunk
        check(raw.length < 65536, 'unexpected model payload size')
      }
      privateFree(raw, 'model input')
      const payload = JSON.parse(raw)
      const question = payload.messages.at(-1)
      check(payload.model === model && payload.stream === false && question.role === 'user' &&
        /^合成訊息 [123]$/.test(question.content), 'unexpected synthetic chat input')
      fixture.calls.push(question.content)
      res.writeHead(200, { 'content-type': 'application/json', connection: 'close' })
      res.end(JSON.stringify({
        choices: [{ finish_reason: 'stop', message: { role: 'assistant', content: '收到 ' + question.content } }],
        usage: { prompt_tokens: 5, completion_tokens: 3 },
      }))
    } catch {
      fixture.failure = new Error('synthetic model rejected an unexpected request')
      res.writeHead(400).end()
    }
  })
  return fixture
}

function launch(ctx, args) {
  // Deliberately do not inherit any user profile, provider, proxy or secret variables.
  const child = spawn(ctx.exe, args, {
    cwd: ctx.home, windowsHide: true, shell: false, stdio: ['pipe', 'pipe', 'ignore'],
    env: {
      SystemRoot: process.env.SystemRoot, WINDIR: process.env.SystemRoot,
      TEMP: ctx.home, TMP: ctx.home, USERPROFILE: ctx.home, LOCALAPPDATA: ctx.home, APPDATA: ctx.home,
      LOKI_BLOOD_HOME: ctx.home, LOKI_BLOOD_SEED: 'off', LOKI_BLOOD_PROVIDER: 'openai_compatible',
      LOKI_BLOOD_MODEL: model, LOKI_BLOOD_PORT: String(ctx.port), LOKI_BLOOD_PERSONA: '合成對話測試',
      LOKI_BLOOD_TOKEN: args[0] === '--serve' ? bootstrap : '',
    },
  })
  const closed = new Promise(resolveClose => {
    child.once('error', () => resolveClose(-1))
    child.once('close', code => resolveClose(code))
  })
  child.stdin.on('error', () => {}) // The process close and protocol assertions report early exits.
  return { child, closed }
}

async function stop(proc) {
  if (proc.child.exitCode === null && proc.child.signalCode === null) proc.child.kill()
  await bounded(proc.closed, 'owned child shutdown')
}

async function asOwner(ctx, work) {
  const proc = launch(ctx, ['--stdio'])
  const lines = createInterface({ input: proc.child.stdout, crlfDelay: Infinity })
  const replies = lines[Symbol.asyncIterator]()
  async function ask(type, data, expected) {
    const req = request(type, data)
    proc.child.stdin.write(JSON.stringify(req) + '\n')
    const line = await bounded(replies.next(), 'owner ' + type)
    check(!line.done, 'owner stdio closed during ' + type)
    if (type !== 'device.add') privateFree(line.value, 'owner ' + type)
    return expect(parse(line.value, 'owner'), req, expected, 'owner')
  }
  try {
    const welcome = await ask('hello', { token: '', device_name: '測試主機' }, 'welcome')
    check(welcome.owner === true && !welcome.device_id, 'empty stdio hello must establish local ownership')
    await work(ask)
    proc.child.stdin.end()
    check(await bounded(proc.closed, 'owner shutdown') === 0, 'owner exited unsuccessfully')
  } finally {
    lines.close()
    await stop(proc)
  }
}

async function addDevice(ask, name) {
  const { device, token } = await ask('device.add', { name }, 'device.added')
  check(device?.name === name && device.id && !device.online && /^loki_[a-f0-9]{64}$/.test(token),
    'device.add must return the new device and a one-time credential')
  check(!identities.some(d => d.id === device.id || d.token === token), 'duplicate pairing identity')
  const hash = createHash('sha256').update(token).digest('hex')
  const result = { name, id: device.id, token, hash }
  identities.push(result)
  return result
}

async function verifyStorage(home, revoked = false) {
  // Inspect only the closed, newly created fixture. Also check raw sidecars,
  // so a plaintext leak outside the current SQLite rows cannot pass unnoticed.
  for (const file of await readdir(home, { recursive: true, withFileTypes: true })) {
    check(!file.isSymbolicLink(), 'unexpected link in the disposable profile')
    if (!file.isFile()) continue
    const bytes = await readFile(join(file.parentPath, file.name))
    for (const secret of [bootstrap, ...identities.map(d => d.token)]) {
      check(!bytes.includes(secret) && !bytes.includes(Buffer.from(secret, 'utf16le')),
        'plaintext credential in the disposable profile')
    }
  }
  const db = new DatabaseSync(join(home, 'blood-history.sqlite3'), { readOnly: true })
  try {
    const { body } = db.prepare('SELECT body FROM blood_profile WHERE id=1').get()
    const registry = JSON.parse(body).devices
    const [admin] = identities
    check(registry.devices.length === identities.length, 'unexpected stored device count')
    check(registry.settings_device === (revoked ? '' : admin.id), 'incorrect persisted admin')
    for (const device of identities) {
      const row = registry.devices.find(r => r.id === device.id)
      check(row?.token_hash === device.hash && !Object.hasOwn(row, 'token'), 'wrong stored credential representation')
      check((row.revoked_at != null) === (revoked && device === admin), 'unexpected revocation state')
    }
  } finally { db.close() }
}

class Peer {
  events = []
  pending = null
  failure = null
  constructor(socket, label) {
    this.socket = socket
    this.label = label
    this.closed = new Promise(done => socket.addEventListener('close', done, { once: true }))
    const fail = error => {
      this.failure ??= error
      this.pending?.reject(this.failure)
    }
    socket.addEventListener('error', () => fail(new Error(label + ' socket error')))
    socket.addEventListener('close', () => fail(new Error(label + ' socket closed')))
    socket.addEventListener('message', ({ data }) => {
      try {
        check(typeof data === 'string', label + ' received a binary frame')
        privateFree(data, label)
        const packet = parse(data, label)
        if (!Object.hasOwn(packet, 'request_id')) {
          this.events.push(packet)
          return
        }
        check(this.pending && packet.request_id === this.pending.id, label + ' received another request’s response')
        this.pending.resolve(packet)
      } catch (err) { fail(err) }
    })
  }
  async ask(type, data, expected) {
    if (this.failure) throw this.failure
    check(!this.pending, 'overlapping requests for ' + this.label)
    const req = request(type, data)
    const slot = Promise.withResolvers()
    this.pending = { ...slot, id: req.request_id }
    try {
      this.socket.send(JSON.stringify(req))
      const reply = await bounded(slot.promise, this.label + ' ' + type)
      return expect(reply, req, expected, this.label)
    } finally { this.pending = null }
  }
  async login(device, admin) {
    const welcome = await this.ask('hello', { token: device.token, device_name: '不可冒用的名稱' }, 'welcome')
    check(welcome.owner === false && welcome.can_configure === admin && welcome.device_id === device.id &&
      welcome.device_name === device.name, this.label + ' returned the wrong identity or privileges')
  }
  async fence(types, room, turn) {
    // A list reply follows all previously queued broadcasts on this socket.
    const reply = await this.ask('conversation.list', {}, this.authorized ? 'conversation.list' : 'unauthorized')
    if (this.failure) throw this.failure
    const sent = this.events.splice(0)
    const actual = sent.map(p => p.type).join(',')
    check(actual === types.join(','), this.label + ' expected [' + types.join(',') + '], got [' + actual + ']')
    for (const event of sent) {
      if (event.type === 'conversation.changed') {
        check(event.data.conversation.id === room && !event.data.turn, this.label + ' unexpected room metadata')
      } else if (event.type === 'conversation.removed') {
        check(event.data.id === room, this.label + ' wrong removed room')
      } else {
        check(event.data.turn.id === turn && event.data.turn.conversation_id === room &&
          event.data.turn.status === 'completed', this.label + ' wrong subscribed turn')
      }
    }
    return reply?.items
  }
}

async function connect(url, label) {
  const socket = new WebSocket(url)
  const peer = new Peer(socket, label)
  try {
    await bounded(new Promise((ready, reject) => {
      socket.addEventListener('open', ready, { once: true })
      socket.addEventListener('error', () => reject(new Error('WebSocket connection failed')), { once: true })
    }), label + ' handshake')
    return peer
  } catch (err) {
    socket.close()
    throw err
  }
}

async function serve(ctx, work) {
  const reservation = tcpServer()
  const port = await bind(reservation)
  await closeServer(reservation)
  const proc = launch(ctx, ['--serve', String(port)])
  proc.child.stdout.resume()
  const url = 'ws://' + address + ':' + port + '/v1/ws'
  const peers = []
  const joinPeer = async label => {
    const peer = await connect(url, label)
    peers.push(peer)
    return peer
  }
  try {
    let root
    for (let attempt = 0; attempt < 120; attempt++) {
      check(proc.child.exitCode === null, 'loopback host exited before accepting connections')
      try { root = await joinPeer('bootstrap'); break } catch { await pause(40) }
    }
    check(root, 'loopback host did not accept a WebSocket')
    const welcome = await root.ask('hello', { token: bootstrap, device_name: '測試連線' }, 'welcome')
    check(welcome.owner === false && welcome.can_configure === false && !welcome.device_id,
      'bootstrap connection must not inherit local owner or admin privileges')
    root.authorized = true
    await work(root, joinPeer, peers)
    for (const peer of peers) {
      if (peer.failure) throw peer.failure
      check(peer.events.length === 0, peer.label + ' received an unexpected trailing notification')
    }
  } finally {
    for (const peer of peers) peer.socket.close()
    try { await bounded(Promise.all(peers.map(p => p.closed)), 'closing fixture sockets') }
    finally { await stop(proc) }
  }
}

async function session(ctx, admin, guest) {
  await serve(ctx, async (bootstrapPeer, joinPeer, peers) => {
    const [a, g, late, anonymous] = await Promise.all(['admin', 'guest', 'delayed', 'anonymous'].map(joinPeer))
    await Promise.all([a.login(admin, true), g.login(guest, false),
      anonymous.ask('hello', { device_name: '假主機', token: '' }, 'unauthorized')])
    a.authorized = g.authorized = true
    const readSettings = { action: 'read', value: null }
    const settings = await a.ask('settings.form', readSettings, 'settings.form')
    check(settings.value.model.model === model, 'wrong host configuration received by admin')
    for (const peer of [g, bootstrapPeer]) await peer.ask('settings.form', readSettings, 'forbidden')
    for (const peer of [a, g, bootstrapPeer]) {
      await peer.ask('device.list', {}, 'forbidden')
      await peer.ask('device.add', { name: '不得建立' }, 'forbidden')
      await peer.ask('device.admin', { id: guest.id }, 'forbidden')
      await peer.ask('device.revoke', { id: admin.id }, 'forbidden')
      await peer.ask('settings.form', { action: 'builtin_tools', value: null }, 'forbidden')
    }
    await anonymous.ask('conversation.create', {}, 'unauthorized')
    const flush = (type, id, watchers = [], turn) => Promise.all(peers.map(peer => {
      const types = peer.authorized && type ? [type] : []
      if (watchers.includes(peer)) types.push('turn.status')
      return peer.fence(types, id, turn)
    }))
    await flush()
    const create = async () => {
      const { conversation } = await a.ask('conversation.create', {}, 'conversation.changed')
      check(conversation.id, 'missing room ID')
      await flush('conversation.changed', conversation.id)
      return conversation.id
    }
    const open = async (peer, id, count) => {
      const snapshot = await peer.ask('conversation.open', { id }, 'conversation.snapshot')
      check(snapshot.conversation.id === id && snapshot.turns.length === count, peer.label + ' snapshot mismatch')
      return snapshot.turns
    }
    const room = await create()
    const second = await create()
    check(room !== second, 'room IDs were reused')
    await open(a, room, 0)
    await open(g, second, 0)
    await flush()
    const send = async (sender, device, n, watchers) => {
      const turn_id = 'fixture-turn-' + n
      const text = '合成訊息 ' + n
      const req = { conversation_id: room, turn_id, text }
      const { turn } = await sender.ask('turn.start', req, 'turn.status')
      if (ctx.fixture.failure) throw ctx.fixture.failure
      check(turn.id === turn_id && turn.device === device.name && turn.status === 'completed' &&
        turn.reply_text === '收到 ' + text && turn.position === n - 1, 'incorrect model result or device on turn ' + n)
      await flush('conversation.changed', room, watchers, turn_id)
      return req
    }
    const first = await send(a, admin, 1, [a])
    await a.ask('turn.start', first, 'turn.status')
    await flush() // an idempotent retry must not broadcast or call the model twice

    // A second socket for the same identity has no inherited subscription or backlog.
    await late.login(guest, false)
    late.authorized = true
    await flush()
    const prior = await open(late, room, 1)
    check(prior[0].id === first.turn_id, 'delayed join did not recover the first turn')
    await send(late, guest, 2, [a, late])
    await open(a, second, 0)
    await open(g, room, 2)
    await bootstrapPeer.ask('activity.watch', { actions: [] }, 'ok')
    await send(g, guest, 3, [g, late, bootstrapPeer])
    await a.ask('conversation.delete', { id: room }, 'ok')
    const lists = await flush('conversation.removed', room)
    for (const items of lists.filter(Boolean)) {
      check(items.length === 1 && items[0].id === second, 'deleted room still listed')
    }
    await late.ask('conversation.open', { id: room }, 'not_found')
    await flush()
    ctx.survivor = second
  })
}

async function run(ctx) {
  let admin, guest
  await asOwner(ctx, async ask => {
    check((await ask('device.list', {}, 'device.list')).items.length === 0, 'profile was not fresh')
    admin = await addDevice(ask, '管理電腦')
    guest = await addDevice(ask, '遊戲電腦')
    await ask('device.admin', { id: admin.id }, 'ok')
    await ask('settings.form', { action: 'builtin_tools', value: null }, 'settings.form')
  })
  await verifyStorage(ctx.home)
  console.log('PASS owner pairing and hash-only storage')
  await session(ctx, admin, guest)
  check(ctx.fixture.calls.join('|') === '合成訊息 1|合成訊息 2|合成訊息 3', 'unexpected model calls')
  await verifyStorage(ctx.home)
  console.log('PASS concurrent roles, private events, subscriptions, delayed join and deletion')

  await asOwner(ctx, async ask => {
    const { items } = await ask('device.list', {}, 'device.list')
    check(items.length === 2 && items.every(item => !item.online && item.last_seen_at != null),
      'presence or last-seen state was incorrect after shutdown')
    await ask('device.revoke', { id: admin.id }, 'ok')
    const left = await ask('device.list', {}, 'device.list')
    check(left.items.length === 1 && left.items[0].id === guest.id, 'revoked admin still listed')
  })
  await verifyStorage(ctx.home, true)
  await serve(ctx, async (root, joinPeer) => {
    const revoked = await joinPeer('revoked')
    const remaining = await joinPeer('remaining guest')
    await revoked.ask('hello', { device_name: admin.name, token: admin.token }, 'unauthorized')
    await remaining.login(guest, false)
    remaining.authorized = true
    const items = await remaining.fence([])
    check(items.length === 1 && items[0].id === ctx.survivor, 'wrong conversation state after restart')
    await remaining.ask('conversation.delete', { id: ctx.survivor }, 'ok')
    await Promise.all([root.fence(['conversation.removed'], ctx.survivor),
      remaining.fence(['conversation.removed'], ctx.survivor), revoked.fence([])])
  })
  await verifyStorage(ctx.home, true)
  console.log('PASS revocation, restart, anonymous isolation and persisted room state')
}

async function main() {
  check(process.argv.length === 3, 'Usage: node pairing.mjs <Loki-Blood.exe>')
  const exe = await realpath(resolve(process.argv[2]))
  const image = await stat(exe)
  for (const file of ['engine.blood', 'peers.blood', 'devices.blood', 'loopback.blood', 'main.blood']) {
    if ((await stat(join(import.meta.dirname, '..', file))).mtimeMs > image.mtimeMs) {
      console.warn('STALE executable predates ' + file + ' — repeat with the final build')
    }
  }
  const parent = resolve(import.meta.dirname, '../../../.build/blood-lab/p2-pairing')
  await mkdir(parent, { recursive: true })
  const scratch = await realpath(parent)
  const home = await mkdtemp(join(scratch, 'fixture-'))
  const fixture = fixtureModel()
  try {
    const port = await bind(fixture.server)
    await run({ exe, home, port, fixture })
    check((await stat(exe)).mtimeMs === image.mtimeMs, 'executable changed during test, rerun the final build')
  } finally {
    await closeServer(fixture.server)
    const actual = await realpath(home)
    check(dirname(actual) === scratch && basename(actual).startsWith('fixture-') &&
      !(await lstat(home)).isSymbolicLink(), 'refusing to remove a different folder')
    await rm(home, { recursive: true, maxRetries: 3 })
  }
}

main().catch(error => {
  const safe = String(error.message).replace(/loki_[0-9a-f]{64}|[0-9a-f]{64}/gi, '[redacted]')
    .replaceAll(bootstrap, '[redacted]')
  console.error('FAIL pairing: ' + safe)
  process.exitCode = 1
})
