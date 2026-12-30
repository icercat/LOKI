// Node 24: node blood/verify/sharing.mjs <path-to-Loki-Blood.exe>
// One embedded owner and concurrent paired sockets. No desktop, discovery,
// real model, hardware access, external address or inherited credentials.
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { lstat, mkdir, mkdtemp, readFile, readdir, realpath, rm } from 'node:fs/promises'
import { createServer as createHttp } from 'node:http'
import { createServer as createTcp } from 'node:net'
import { basename, dirname, join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { isDeepStrictEqual } from 'node:util'

const IP = '127.0.0.1'
const MODEL = 'shared-fixture-model'
const DISABLED = 'shared-fixture-no-bootstrap'
const issued = []
let serial = 0
class Failure extends Error {}
function check(ok, why) { if (!ok) throw new Failure(why) }

// Only fixed labels are printed, never a request, response, child output or
// exception from the transport. Keep even synthetic pairing material private.
function safe(text, label) {
  check(!/loki_[0-9a-f]{64}|token_hash|settings_device|api_key/i.test(text) &&
    !text.includes(DISABLED) && !issued.some(d => text.includes(d.token)), label + ' leaked private fields')
}
function json(text, label) {
  try { return JSON.parse(text) } catch { throw new Failure(label + ' returned malformed JSON') }
}

// A guard against hangs, never a measurement or a substitute for a reply.
async function guard(promise, label) {
  let timer
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Failure(label + ' did not complete')), 20000)
    })])
  } finally { clearTimeout(timer) }
}

async function listen(server) {
  server.listen({ host: IP, port: 0, exclusive: true })
  await once(server, 'listening')
  const bound = server.address()
  check(bound.address === IP && bound.port >= 1024, 'expected an ephemeral IPv4 loopback port')
  return bound.port
}
async function close(server) {
  if (!server.listening) return
  const stopped = once(server, 'close')
  server.close()
  server.closeAllConnections?.()
  await guard(stopped, 'fixture listener shutdown')
}

function modelFixture() {
  const state = { calls: [], failed: false }
  state.server = createHttp(async (req, res) => {
    try {
      check(req.socket.remoteAddress === IP && req.method === 'POST' &&
        req.url === '/v1/chat/completions' && !req.headers.authorization && !req.headers['x-api-key'],
      'unexpected model transport')
      let text = ''
      req.setEncoding('utf8')
      for await (const chunk of req) {
        text += chunk
        check(text.length <= 65536, 'unbounded fixture request')
      }
      safe(text, 'model')
      const body = json(text, 'model')
      const input = body.messages.at(-1)
      check(body.model === MODEL && body.stream === false && !body.tools &&
        input.role === 'user' && /^合成訊息 [12]$/.test(input.content), 'unexpected synthetic model input')
      state.calls.push(input.content)
      res.writeHead(200, { 'Content-Type': 'application/json', Connection: 'close' })
      res.end(JSON.stringify({
        choices: [{ message: { role: 'assistant', content: '合成回答 ' + state.calls.length }, finish_reason: 'stop' }],
        usage: { prompt_tokens: 8, completion_tokens: 3 },
      }))
    } catch {
      state.failed = true
      res.writeHead(400).end()
    }
  })
  return state
}

function launch(ctx, args) {
  const child = spawn(ctx.exe, args, {
    shell: false, windowsHide: true, cwd: ctx.root, stdio: ['pipe', 'pipe', 'ignore'],
    env: {
      SystemRoot: process.env.SystemRoot, WINDIR: process.env.SystemRoot,
      TEMP: ctx.root, TMP: ctx.root, LOCALAPPDATA: ctx.root, APPDATA: ctx.root, USERPROFILE: ctx.root,
      LOKI_BLOOD_HOME: ctx.home, LOKI_BLOOD_SEED: 'off', LOKI_BLOOD_DISCOVERABLE: 'no',
      // Unlike --serve, --stdio-shared must ignore even a supplied bootstrap.
      LOKI_BLOOD_TOKEN: DISABLED,
    },
  })
  child.stdin.on('error', () => {})
  const exited = new Promise(done => {
    child.once('error', () => done(-1))
    child.once('close', (code, signal) => done(signal ? -1 : code))
  })
  return { child, exited }
}
async function reap(proc) {
  if (proc.child.exitCode === null && proc.child.signalCode === null) proc.child.kill()
  await guard(proc.exited, 'fixture process cleanup')
}
async function devices(ctx, op, ...args) {
  const proc = launch(ctx, ['device', op, ...args])
  let output = ''
  proc.child.stdout.setEncoding('utf8')
  proc.child.stdout.on('data', chunk => { output += chunk })
  proc.child.stdin.end()
  try {
    check(await guard(proc.exited, 'local device ' + op) === 0, 'local device ' + op + ' failed')
    if (op !== 'add') safe(output, 'local CLI')
    return json(output, 'local device ' + op)
  } finally { await reap(proc) }
}
async function register(ctx, name) {
  const { id, token } = await devices(ctx, 'add', name)
  check(typeof id === 'string' && id.length > 0 && /^loki_[a-f0-9]{64}$/.test(token) &&
    !issued.some(d => d.id === id || d.token === token), 'invalid or duplicate local pairing')
  const d = { id, token, name }
  issued.push(d)
  return d
}

class Endpoint {
  events = []
  pending = null
  failure = null
  constructor(label, send) { this.label = label; this.send = send }
  fail(error) {
    this.failure ??= error
    this.pending?.reject(this.failure)
  }
  receive(raw, owner = false) {
    try {
      check(typeof raw === 'string', this.label + ' received a non-text message')
      safe(raw, this.label)
      const frame = json(raw, this.label)
      check(frame?.v === 1 && typeof frame.type === 'string', this.label + ' invalid envelope')
      if (!Object.hasOwn(frame, 'request_id')) {
        check(!owner, 'owner stdio received unsolicited socket traffic')
        this.events.push(frame)
        return
      }
      const pending = this.pending
      check(pending && frame.request_id === pending.id && !pending.replied,
        this.label + ' received a duplicate or cross-client reply')
      pending.replied = true
      pending.resolve(frame)
    } catch (err) { this.fail(err) }
  }
  async ask(type, data = {}, expected = 'ok') {
    if (this.failure) throw this.failure
    check(!this.pending, this.label + ' already has a pending request')
    const id = 'sharing-' + (++serial)
    this.pending = { ...Promise.withResolvers(), id }
    const label = this.label + ' ' + type
    try {
      this.send(JSON.stringify({ v: 1, request_id: id, type, data }))
      const frame = await guard(this.pending.promise, label)
      const error = ['unauthorized', 'forbidden', 'conflict', 'bad_message', 'invalid_settings', 'not_found'].includes(expected)
      check(error ? frame.type === 'error' && frame.data?.code === expected : frame.type === expected,
        label + ' expected ' + expected)
      return frame.data
    } finally { this.pending = null }
  }
  async login(device, admin) {
    const welcome = await this.ask('hello', { device_name: '不能自行指定身分', token: device.token }, 'welcome')
    check(welcome.owner === false && welcome.device_id === device.id && welcome.device_name === device.name &&
      welcome.can_configure === admin, this.label + ' did not get its registered role')
  }
  async form(action, value = null, expected = 'settings.form') {
    const reply = await this.ask('settings.form', { action, value }, expected)
    return reply?.value
  }
  save(section, previous, change, expected) {
    return this.form('save', { section, previous, change }, expected)
  }
  // The server queues earlier events before this socket's list reply. A
  // successful barrier proves presence and absence without sleep-based checks.
  async fence(expected = [], authorized = true) {
    const result = await this.ask('conversation.list', {}, authorized ? 'conversation.list' : 'unauthorized')
    if (this.failure) throw this.failure
    const frames = this.events.splice(0)
    check(frames.length === expected.length, this.label + ' unexpected event count')
    for (const [i, [type, id]] of expected.entries()) {
      const event = frames[i]
      check(event.type === type, this.label + ' expected ' + type + ' in delivery order')
      if (type === 'conversation.changed') {
        check(event.data?.conversation?.id === id && !event.data.turn && !event.data.value &&
          !JSON.stringify(event.data).includes('合成回答'), this.label + ' leaked a private turn in metadata')
      } else if (type === 'conversation.removed') {
        check(isDeepStrictEqual(event.data, { id }), this.label + ' invalid deletion event')
      } else {
        check(type === 'turn.status' && event.data?.turn?.id === id &&
          event.data.turn.status === 'completed', this.label + ' wrong turn subscription')
      }
    }
    return result?.items
  }
}

async function shared(ctx, run) {
  const reservation = createTcp()
  const port = await listen(reservation)
  await close(reservation)
  const proc = launch(ctx, ['--stdio-shared', IP, String(port)])
  const owner = new Endpoint('owner', raw => proc.child.stdin.write(raw + '\n'))
  const output = createInterface({ input: proc.child.stdout, crlfDelay: Infinity })
  output.on('line', raw => owner.receive(raw, true))
  output.on('close', () => {
    if (owner.pending && !owner.pending.replied) owner.fail(new Failure('owner pipe closed before its reply'))
  })
  const peers = []
  const connect = async name => {
    const ws = new WebSocket('ws://' + IP + ':' + port + '/v1/ws')
    const peer = new Endpoint(name, raw => ws.send(raw))
    peers.push(peer)
    peer.closed = new Promise(done => ws.addEventListener('close', () => {
      if (peer.pending && !peer.pending.replied) peer.fail(new Failure(name + ' disconnected during request'))
      done()
    }, { once: true }))
    ws.addEventListener('message', e => peer.receive(e.data))
    await guard(new Promise((done, reject) => {
      ws.addEventListener('open', done, { once: true })
      ws.addEventListener('error', () => reject(new Failure(name + ' handshake failed')), { once: true })
    }), name + ' handshake')
    return peer
  }
  try {
    // The owner loop starts only after the listener is bound. No readiness polling.
    const hello = await owner.ask('hello', { token: '', device_name: '本機擁有者' }, 'welcome')
    check(hello.owner === true && !hello.device_id, 'stdio did not retain local ownership')
    await run(owner, connect)
    // Close stdin while clients are still present. Normal EOF must wake the
    // poller, release the profile lock and close every connection by itself.
    proc.child.stdin.end()
    check(await guard(proc.exited, 'owner EOF') === 0, 'shared host did not exit cleanly')
    await guard(Promise.all(peers.map(p => p.closed)), 'peer shutdown after EOF')
    for (const peer of [owner, ...peers]) {
      if (peer.failure) throw peer.failure
      check(peer.events.length === 0, peer.label + ' received unexpected trailing events')
    }
  } finally {
    output.close()
    await reap(proc)
  }
}

async function configuration(ctx, owner, admin, client) {
  const before = await admin.form('read')
  const local = await owner.form('read')
  check(isDeepStrictEqual(local, before), 'admin and owner disagree about initial settings')
  for (const section of ['model', 'memory', 'hearing', 'commands', 'files', 'search', 'dream']) {
    check(before[section] && typeof before[section] === 'object', 'missing settings section ' + section)
  }
  check(!('microphone' in before || 'devices' in before || 'persona' in before || 'history' in before),
    'local-only data in settings snapshot')
  await client.form('read', null, 'forbidden')
  await client.save('search', before.search, { kind: 'off', base_url: '' }, 'forbidden')
  for (const peer of [admin, client]) {
    await peer.ask('device.list', {}, 'forbidden')
    await peer.ask('device.admin', { id: ctx.client.id }, 'forbidden')
    await peer.ask('device.revoke', { id: ctx.admin.id }, 'forbidden')
    await peer.form('builtin_tools', null, 'forbidden')
  }
  check(await owner.form('builtin_tools') === false, 'fresh profile unexpectedly enabled tools')
  const change = {
    kind: 'openai_compatible', model: MODEL, base_url: 'http://' + IP + ':' + ctx.modelPort + '/v1',
    limits: { context_tokens: 8192, max_output_tokens: 512 },
  }
  await admin.save('model', before.model, { ...change, base_url: 'invalid' }, 'bad_message')
  const updated = await admin.save('model', before.model, change)
  check(updated.model.model === MODEL && updated.model.base_url === change.base_url &&
    isDeepStrictEqual(updated.model.limits, change.limits), 'model save not reflected')
  await owner.save('model', local.model, change, 'conflict')
  // Stale data in a different section must not cause a conflict or revert model.
  const off = { kind: 'off', base_url: '', api_key: null }
  const disabled = await owner.save('search', local.search, off)
  check(disabled.search.kind === 'off' && !disabled.search.has_key && disabled.model.model === MODEL,
    'cross-section update clobbered another section')
  await admin.save('search', before.search, off, 'conflict')
  const commands = { enabled: false, folders: [], reviewer: '  fixture-reviewer  ' }
  const saved = await admin.save('commands', before.commands, commands)
  check(saved.commands.reviewer === 'fixture-reviewer' && !saved.commands.enabled, 'reviewer normalization failed')
  await admin.save('files', before.files, { folders: [ctx.home], write: false }, 'invalid_settings')
  await admin.save('files', before.files, { folders: [ctx.root], write: false }, 'invalid_settings')
  const files = await admin.save('files', before.files, { folders: [ctx.docs, ctx.docs], write: false })
  check(isDeepStrictEqual(files.files, { folders: [ctx.docs], write: false }), 'remote folder policy mismatch')
  const memory = await admin.save('memory', before.memory, { kind: 'off' })
  check(memory.memory.kind === 'off', 'memory was not disabled')
  const view = await owner.form('read')
  check(isDeepStrictEqual(view, memory) && isDeepStrictEqual(view, await admin.form('read')),
    'settings changes did not reach all authorized readers')
  check(ctx.model.calls.length === 0, 'settings operations contacted a model')
  return view
}

async function exercise(ctx) {
  await shared(ctx, async (owner, connect) => {
    const [a, g, other, anon] = await Promise.all(['admin', 'client', 'second client socket', 'anonymous'].map(connect))
    await Promise.all([a.login(ctx.admin, true), g.login(ctx.client, false), other.login(ctx.client, false)])
    for (const token of ['', DISABLED]) {
      await anon.ask('hello', { device_name: '匿名', token }, 'unauthorized')
    }
    const barrier = async (first = [], second = [], third = []) => {
      await Promise.all([a.fence(first), g.fence(second), other.fence(third), anon.fence([], false)])
    }
    ctx.settings = await configuration(ctx, owner, a, g)
    await barrier()
    console.log('PASS local owner, delegated settings, ordinary clients and per-section conflicts')

    const { conversation } = await owner.ask('conversation.create', {}, 'conversation.changed')
    const id = conversation.id
    check(id, 'owner did not create a conversation')
    const changed = [['conversation.changed', id]]
    await barrier(changed, changed, changed)
    await a.ask('conversation.open', { id }, 'conversation.snapshot')
    await g.ask('conversation.open', { id }, 'conversation.snapshot')
    const turn = async (sender, n) => {
      const request = { conversation_id: id, turn_id: 'shared-turn-' + n, text: '合成訊息 ' + n }
      const { turn: item } = await sender.ask('turn.start', request, 'turn.status')
      check(!ctx.model.failed && item.id === request.turn_id && item.status === 'completed' &&
        item.reply_text === '合成回答 ' + n, 'synthetic turn ' + n + ' did not complete')
      return [...changed, ['turn.status', item.id]]
    }
    const first = await turn(owner, 1)
    await barrier(first, first, changed)
    const snapshot = await other.ask('conversation.open', { id }, 'conversation.snapshot')
    check(snapshot.turns.length === 1 && snapshot.turns[0].id === 'shared-turn-1', 'delayed subscription mismatch')
    const second = await turn(g, 2)
    await barrier(second, second, second)
    const local = await owner.ask('conversation.open', { id }, 'conversation.snapshot')
    check(local.turns.length === 2 && local.turns[1].device === ctx.client.name, 'client changes missing on the owner')
    check(isDeepStrictEqual(ctx.model.calls, ['合成訊息 1', '合成訊息 2']), 'unexpected synthetic model calls')
    console.log('PASS owner-to-client and client-to-client events with connection-local subscriptions')

    // Transfer management live, then revoke both sockets of the new admin.
    await owner.ask('device.admin', { id: ctx.client.id })
    await a.form('read', null, 'forbidden')
    check(isDeepStrictEqual(await g.form('read'), ctx.settings), 'new admin permissions not effective')
    await barrier()
    await owner.ask('device.revoke', { id: ctx.client.id })
    await guard(Promise.all([g.closed, other.closed]), 'revocation of both active sockets')
    const rejected = await connect('revoked reconnect')
    await rejected.ask('hello', { token: ctx.client.token, device_name: ctx.client.name }, 'unauthorized')
    await owner.ask('conversation.delete', { id })
    await Promise.all([a.fence([['conversation.removed', id]]), anon.fence([], false), rejected.fence([], false)])
    await a.ask('conversation.open', { id }, 'not_found')
    const list = await owner.ask('device.list', {}, 'device.list')
    check(list.items.length === 1 && list.items[0].id === ctx.admin.id, 'unexpected active devices after revocation')
  })

  // A separate local invocation proves the session lock was released.
  const list = await devices(ctx, 'list')
  check(list.items.length === 1 && list.items[0].id === ctx.admin.id && !list.items[0].online,
    'device state not durable after owner EOF')
  await shared(ctx, async (owner, connect) => {
    const remaining = await connect('remaining ordinary device')
    await remaining.login(ctx.admin, false)
    await remaining.form('read', null, 'forbidden')
    const revoked = await connect('revoked after restart')
    await revoked.ask('hello', { token: ctx.client.token, device_name: ctx.client.name }, 'unauthorized')
    check(isDeepStrictEqual(await owner.form('read'), ctx.settings), 'settings did not survive restart')
    check((await remaining.fence()).length === 0, 'deleted conversation returned after restart')
    await revoked.fence([], false)
  })
  console.log('PASS live reassignment, multi-socket revocation, restart, EOF and profile unlock')
}

async function main() {
  check(process.argv.length === 3, 'Usage: node sharing.mjs <Loki-Blood.exe>')
  const exe = await realpath(resolve(process.argv[2]))
  const lab = await realpath(resolve(import.meta.dirname, '../../../.build/blood-lab'))
  const root = await mkdtemp(join(lab, 'verify-sharing-'))
  const ctx = { exe, root, home: join(root, 'profile'), docs: join(root, 'empty-docs'), model: modelFixture() }
  try {
    await mkdir(ctx.docs)
    ctx.modelPort = await listen(ctx.model.server)
    check((await devices(ctx, 'list')).items.length === 0, 'temporary profile was not empty')
    ctx.admin = await register(ctx, '管理電腦')
    ctx.client = await register(ctx, '遊戲電腦')
    check((await devices(ctx, 'admin', ctx.admin.id)).ok === true, 'could not delegate settings')
    await exercise(ctx)
    for (const entry of await readdir(ctx.home, { recursive: true, withFileTypes: true })) {
      check(!entry.isSymbolicLink(), 'unexpected link inside synthetic profile')
      if (!entry.isFile()) continue
      const bytes = await readFile(join(entry.parentPath, entry.name))
      for (const { token } of issued) {
        check(!bytes.includes(token) && !bytes.includes(Buffer.from(token, 'utf16le')), 'plaintext pairing data on disk')
      }
    }
    console.log('PASS isolated profile contains no plaintext device credentials')
  } finally {
    await close(ctx.model.server)
    const actual = await realpath(root)
    check(dirname(actual) === lab && basename(actual).startsWith('verify-sharing-') &&
      !(await lstat(root)).isSymbolicLink(), 'refusing to remove an unrelated directory')
    await rm(root, { recursive: true, maxRetries: 3 })
  }
}

main().catch(err => {
  console.error('FAIL sharing: ' + (err instanceof Failure ? err.message : 'fixture or transport error'))
  process.exitCode = 1
})
