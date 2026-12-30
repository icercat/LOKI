// Node 24: node privacy.mjs <local Loki-Blood.exe> [scratch-parent]
// Functional checks only. Use fresh profiles, local stdio and one loopback
// HTTP fixture. The native program receives no inherited app settings.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { once } from 'node:events'
import { lstat, mkdtemp, realpath, rm } from 'node:fs/promises'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { DatabaseSync } from 'node:sqlite'

const [program, scratch = tmpdir()] = process.argv.slice(2)
assert(program && process.argv.length <= 4, 'Usage: node privacy.mjs <Loki-Blood.exe> [scratch-parent]')
assert(Number(process.versions.node.split('.')[0]) >= 24, 'Node 24 or later is required')

function local(path) {
  const full = resolve(path)
  assert(!/^[\\/]{2}/.test(full), 'Use local paths')
  return full
}

const exe = await realpath(local(program))
assert((await lstat(local(exe))).isFile() && /\.exe$/i.test(exe), 'Pass the local Blood executable')
const parent = local(await realpath(local(scratch)))
const assets = join(dirname(exe), 'assets')
async function optionalStat(path) {
  try {
    return await lstat(path)
  } catch (error) {
    if (error.code === 'ENOENT') return undefined
    throw error
  }
}

async function hasPacks() {
  for (const folder of [assets, join(assets, 'games')]) {
    const info = await optionalStat(folder)
    if (!info?.isDirectory() || info.isSymbolicLink()) return false
  }
  for (const name of ['star-rail.md', 'star-rail-portraits.md', 'genshin-impact.md']) {
    const info = await optionalStat(join(assets, 'games', name))
    if (!info?.isFile() || info.isSymbolicLink()) return false
  }
  return true
}

const packs = await hasPacks()
const loopback = '127.0.0.1'
const model = 'synthetic-privacy-chat'
const wav = Buffer.alloc(44 + 32)
wav.write('RIFF')
wav.writeUInt32LE(wav.length - 8, 4)
wav.write('WAVEfmt ', 8)
wav.writeUInt32LE(16, 16)
wav.writeUInt16LE(1, 20)
wav.writeUInt16LE(1, 22)
wav.writeUInt32LE(16000, 24)
wav.writeUInt32LE(32000, 28)
wav.writeUInt16LE(2, 32)
wav.writeUInt16LE(16, 34)
wav.write('data', 36)
wav.writeUInt32LE(wav.length - 44, 40)
wav.writeInt16LE(-12345, 44)
wav.writeInt16LE(23456, 46)

const calls = []
const faults = []
const server = createServer(async (req, res) => {
  try {
    assert.equal(req.socket.remoteAddress, loopback)
    assert.equal(req.headers.host, loopback + ':' + server.address().port)
    assert.equal(req.method, 'POST')
    assert.equal(req.headers.authorization, undefined)
    const chunks = []
    for await (const part of req) chunks.push(part)
    const bytes = Buffer.concat(chunks)
    const type = req.headers['content-type'] ?? ''
    const body = type.startsWith('application/json') ? JSON.parse(bytes.toString()) : bytes
    calls.push({ url: req.url, type, body })
    let answer
    if (req.url === '/v1/audio/speech') {
      res.writeHead(200, { 'content-type': 'audio/wav', 'content-length': wav.length })
      res.end(wav)
      return
    } else if (req.url === '/v1/audio/transcriptions') {
      answer = { text: '　合成聽寫成功。　' }
    } else {
      assert.equal(req.url, '/v1/chat/completions')
      assert.equal(body.model, model)
      assert.equal(body.stream, false)
      const translate = body.messages[0].content.includes('音声読み上げ用')
      const content = translate ? '<think>隱藏推理</think>3秒待ってね。' : '合成回答 🦊'
      answer = { choices: [{ message: { role: 'assistant', content }, finish_reason: 'stop' }] }
    }
    res.writeHead(200, { 'content-type': 'application/json' })
    res.end(JSON.stringify(answer))
  } catch (error) {
    faults.push(error)
    res.writeHead(400).end()
  }
})

// Every request is a single JSON line with a unique correlation ID. A
// watchdog only breaks a hung child and never reports elapsed time.
async function session(dir, run, seed = false) {
  const port = server.address().port
  const env = {
    HOME: dir, USERPROFILE: dir, LOCALAPPDATA: dir, APPDATA: dir,
    TMP: dir, TEMP: dir, TMPDIR: dir, NO_PROXY: loopback,
    LOKI_BLOOD_HOME: join(dir, 'profile'),
    LOKI_BLOOD_PROVIDER: 'openai_compatible',
    LOKI_BLOOD_MODEL: model, LOKI_BLOOD_PORT: String(port),
  }
  if (!seed || !packs) env.LOKI_BLOOD_SEED = 'off'
  if (process.env.SystemRoot) {
    env.SystemRoot = process.env.SystemRoot
    env.WINDIR = env.SystemRoot
    env.PATH = join(env.SystemRoot, 'System32')
  }
  const child = spawn(exe, ['--stdio'], { cwd: dir, env, windowsHide: true, stdio: 'pipe' })
  let serial = 0
  let stderr = ''
  let pipeError
  child.stderr.setEncoding('utf8')
  child.stderr.on('data', text => { stderr = (stderr + text).slice(-512) })
  child.stdin.on('error', error => { pipeError = error })
  child.on('error', error => { pipeError = error })
  const closed = new Promise(done => child.once('close', (code, signal) => done({ code, signal })))
  const output = createInterface({ input: child.stdout, crlfDelay: Infinity })
  const rows = output[Symbol.asyncIterator]()
  const watchdog = () => setTimeout(() => child.kill(), 30000).unref()

  async function ask(type, data, expected = type, code) {
    const request_id = 'privacy-' + (++serial)
    const label = [type, data?.action, data?.section, request_id].filter(Boolean).join(' ')
    const timer = watchdog()
    try {
      child.stdin.write(JSON.stringify({ v: 1, request_id, type, data }) + '\n')
      const line = await rows.next()
      assert(!line.done, label + ' ended without reply: ' + (pipeError?.message ?? stderr))
      const msg = JSON.parse(line.value)
      assert.equal(msg.v, 1, label)
      assert.equal(msg.request_id, request_id, label)
      assert.equal(msg.type, expected, label + ' returned ' + msg.type + ' ' + (msg.data?.code ?? ''))
      if (code) assert.equal(msg.data.code, code, label)
      return msg.data
    } finally {
      clearTimeout(timer)
    }
  }

  const form = async (action, value = null) => (await ask('settings.form', { action, value })).value
  const room = async () => (await ask('conversation.create', {}, 'conversation.changed')).conversation.id
  async function chat(conversation_id, turn_id, text) {
    const before = calls.length
    const { turn } = await ask('turn.start', { conversation_id, turn_id, text }, 'turn.status')
    assert.equal(turn.status, 'completed', turn.error?.detail)
    assert.equal(turn.reply_text, '合成回答 🦊')
    assert.equal(calls.length, before + 1)
    assert.equal(calls[before].url, '/v1/chat/completions')
    const { messages } = calls[before].body
    assert.deepEqual(messages.at(-1), { role: 'user', content: text })
    return messages
  }

  let completed = false
  try {
    const hello = await ask('hello', { token: '', device_name: '合成測試裝置' }, 'welcome')
    assert.equal(hello.owner, true)
    const { model: cfg } = await form('read')
    assert.equal(cfg.base_url, 'http://' + loopback + ':' + port + '/v1')
    assert.equal(cfg.model, model)
    await run({ ask, form, room, chat, port })
    completed = true
  } finally {
    const timer = watchdog()
    child.stdin.end()
    const exit = await closed
    clearTimeout(timer)
    output.close()
    if (completed) {
      assert.equal(exit.code, 0, 'stdio exit: ' + (exit.signal ?? stderr))
      assert(!pipeError, pipeError?.message)
    }
  }
}

function revision(docs) {
  const hash = createHash('sha256')
  for (const value of [docs.personality, docs.system_prompt]) {
    const size = Buffer.alloc(8)
    size.writeBigUInt64BE(BigInt(Buffer.byteLength(value)))
    hash.update(size).update(value)
  }
  return hash.digest('hex')
}

async function prompts(dir) {
  const docs = { personality: '　測試狐狸 🦊\r\n第二段　', system_prompt: '\t只回答合成資料。\n' }
  const next = revision(docs)
  let initial
  let backup
  await session(dir, async ({ ask, form }) => {
    initial = await form('prompt_get')
    assert.deepEqual(await form('prompt_status'), { revision: initial.revision })
    const receipt = await form('prompt_sync', { expected: initial.revision, docs })
    backup = receipt.backup
    assert(backup)
    assert.deepEqual(receipt, { revision: next, backup })
    const bad = { expected: initial.revision, docs: { ...docs, personality: '過期寫入' } }
    await ask('settings.form', { action: 'prompt_sync', value: bad }, 'error', 'conflict')
    assert.deepEqual(await form('prompt_sync', { expected: next, docs }), { revision: next, backup: null })
    assert.equal((await form('prompt_backup_list', { limit: 5 })).total, 1)
  })
  await session(dir, async ({ ask, form, room, chat }) => {
    assert.deepEqual((await form('prompt_get')).docs, docs)
    assert.deepEqual((await form('prompt_backup_get', { id: backup })).docs, initial.docs)
    const messages = await chat(await room(), 'prompt-test', '合成問題')
    assert(messages[0].content.startsWith('測試狐狸 🦊\r\n第二段\n\n只回答合成資料。'))
    assert(!JSON.stringify(messages).includes('過期寫入'))
    await ask('settings.form', { action: 'prompt_restore', value: { expected: initial.revision, id: backup } }, 'error', 'conflict')
    assert.equal((await form('prompt_restore', { expected: next, id: backup })).revision, initial.revision)
  })
  await session(dir, async ({ form }) => {
    assert.deepEqual((await form('prompt_get')).docs, initial.docs)
  })
}

async function settings(dir) {
  let current
  let changed
  await session(dir, async ({ ask, form }) => {
    const section = 'blood_model'
    const { text: previous } = await ask('settings.get', { section }, 'settings.value')
    const raw = { ...JSON.parse(previous), context_tokens: 16384, max_output: 768 }
    const { text } = await ask('settings.set', { section, previous, text: JSON.stringify(raw) }, 'settings.value')
    assert.deepEqual(JSON.parse(text), raw)
    changed = text
    await ask('settings.set', { section, previous, text: previous }, 'error', 'conflict')
    await ask('settings.set', { section, previous: text, text: JSON.stringify({ ...raw, port: 0 }) }, 'error', 'invalid_settings')
    assert.equal((await ask('settings.get', { section }, 'settings.value')).text, text)

    const saved = await form('blood_preferences')
    current = { ...saved, memory: false, idle_minutes: '45' }
    assert.deepEqual(await form('blood_preferences', { previous: saved, change: current }), current)
    await ask('settings.form', {
      action: 'blood_preferences', value: { previous: saved, change: { ...saved, persona: '過期設定' } },
    }, 'error', 'conflict')
    assert.deepEqual(await form('blood_preferences'), current)
  })
  await session(dir, async ({ ask, form }) => {
    assert.equal((await ask('settings.get', { section: 'blood_model' }, 'settings.value')).text, changed)
    assert.deepEqual(await form('blood_preferences'), current)
  })
}

async function knowledge(dir) {
  const fact = '我的私人代號是雪松八號 🦊'
  const guide = '霓虹船塢的合成遊戲寶箱在北側'
  const query = packs ? '貝洛伯格' : '霓虹船塢'
  const subject = packs ? '布洛妮婭' : guide
  let memoryId
  let guideId
  let gameId
  await session(dir, async ({ ask, form, room, chat }) => {
    assert.deepEqual((await ask('memory.list')).items, [])
    const initial = await form('knowledge_list', {})
    if (packs) {
      assert(initial.items.some(item => item.source === 'hsr'))
      assert(initial.items.some(item => item.source === 'genshin'))
      const legacy = await form('game_memory', 'hsr')
      assert.equal(legacy.added, 0)
      assert(legacy.skipped > 0)
      assert.deepEqual((await ask('memory.list')).items, [])
    } else {
      assert.equal(initial.total, 0)
    }
    assert.deepEqual(await form('memory_import', [fact, fact]), { added: 1, skipped: 1 })
    assert.deepEqual(await form('knowledge_import', [guide]), { added: 1, skipped: 0 })
    const facts = (await ask('memory.list')).items
    assert.deepEqual(facts.map(row => row.text), [fact])
    memoryId = facts[0].id
    const manual = (await form('knowledge_list', { query: '霓虹船塢' })).items.find(row => row.text === guide)
    assert.equal(manual?.source, 'manual')
    guideId = manual.id
    const game = (await form('knowledge_list', { query })).items[0]
    assert(game.text.includes(subject))
    if (packs) assert.equal(game.source, 'hsr')
    gameId = game.id
    assert.equal((await form('knowledge_remove', memoryId)).removed, false)
    const messages = await chat(await room(), 'both', query)
    const ref = messages.find(m => m.content.includes('<facts>'))
    assert.equal(ref?.role, 'user')
    assert(ref.content.includes(fact) && ref.content.includes('<knowledge>') && ref.content.includes(subject))
    const previous = await form('blood_preferences')
    await form('blood_preferences', { previous, change: { ...previous, memory: false } })
  }, true)

  await session(dir, async ({ ask, form, room, chat }) => {
    assert.equal((await form('blood_preferences')).memory, false)
    const seen = await chat(await room(), 'only-knowledge', query)
    const text = seen.map(m => m.content).join('\n')
    assert(text.includes('<knowledge>') && text.includes(subject))
    assert(!text.includes(fact) && !text.includes('<facts>'))
    assert.deepEqual((await ask('memory.list')).items.map(m => m.id), [memoryId])
    assert.equal((await form('knowledge_remove', gameId)).removed, true)
    assert.deepEqual((await ask('memory.list')).items.map(m => m.id), [memoryId])
    await ask('memory.remove', { id: memoryId }, 'ok')
  }, true)

  await session(dir, async ({ ask, form }) => {
    assert.deepEqual((await ask('memory.list')).items, [])
    const rows = (await form('knowledge_list', {})).items
    assert(!rows.some(row => row.id === gameId || row.text.includes(fact)))
    if (packs) {
      assert(rows.some(row => row.id === guideId && row.text === guide))
      assert(!(await form('knowledge_list', { query })).items.some(row => row.text.includes(subject)))
    } else {
      assert.equal(rows.length, 0)
    }
  }, true)
}

// Inspect only the generated database after its writer has exited. Confirm
// removal of attachment bytes from the corresponding profile rows.
async function persisted(dir, check) {
  const file = join(dir, 'profile', 'blood-history.sqlite3')
  assert.equal(await realpath(file), file)
  assert((await lstat(file)).isFile())
  const db = new DatabaseSync(file, { readOnly: true })
  try {
    const row = db.prepare('SELECT marker,body FROM blood_profile WHERE id=1').get()
    assert.equal(row.marker, 'LOKI/Blood/Journal')
    check({
      profile: row.body,
      files: JSON.parse(row.body).attachments.files,
      rooms: db.prepare('SELECT id FROM blood_rooms').all().map(row => row.id),
      turns: db.prepare('SELECT id FROM blood_turns').all().map(row => row.id),
    })
  } finally {
    db.close()
  }
}

async function attachments(dir) {
  const name = '遊戲 說明🦊.txt'
  const source = '甲行「雪山」\r\n第二行\t日文 こんにちは\n表情 🦊 和 "引號" 與 \\\n最後一行'
  const bytes = Buffer.from(source)
  const sibling = '另一個房間的合成註記'
  let a, b, path, other
  await session(dir, async ({ ask, room }) => {
    a = await room()
    b = await room()
    // Split a multibyte scalar and a padded base64 group, then reload.
    const head = { conversation_id: a, name, data: bytes.subarray(0, 2).toString('base64') }
    path = (await ask('file.add', head, 'file.added')).path
    assert.equal(path, '/inbox/' + a + '/' + name)
    const tail = { ...head, path, data: bytes.subarray(2).toString('base64') }
    await ask('file.add', { ...tail, conversation_id: b }, 'error', 'bad_message')
    assert.equal((await ask('file.add', tail, 'file.added')).path, path)
    const file = { conversation_id: b, name: '獨立.md', data: Buffer.from(sibling).toString('base64') }
    other = (await ask('file.add', file, 'file.added')).path
    await ask('file.add', { ...head, data: 'YR==' }, 'error', 'bad_message')
  })
  await persisted(dir, ({ files, rooms }) => {
    assert(rooms.includes(a) && rooms.includes(b))
    assert.equal(files.length, 2)
    assert.equal(files.find(file => file.room === a)?.body, bytes.toString('base64'))
  })
  await session(dir, async ({ ask, chat }) => {
    const messages = await chat(a, 'attachment-A', '先看第一行。\n再看第二行。\n@' + path + '\n@' + path)
    const refs = messages.filter(m => m.content.includes('使用者選取的附件'))
    assert.equal(refs.length, 1)
    assert.equal(refs[0].role, 'user')
    const rows = refs[0].content.split('\n').filter(line => line.startsWith('{"path":'))
    assert.deepEqual(rows.map(line => JSON.parse(line)), [{ path, text: source }])
    assert(!JSON.stringify(messages).includes(sibling))
    const cross = await chat(b, 'attachment-B', '只看這個房間的資料\n@' + path)
    assert(!cross.some(m => m.content.includes('甲行') || m.content.includes('使用者選取的附件')))
    await ask('conversation.delete', { id: a }, 'ok')
    await ask('conversation.open', { id: a }, 'error', 'not_found')
  })
  await persisted(dir, ({ files, rooms, turns }) => {
    assert(!rooms.includes(a) && rooms.includes(b))
    assert(!turns.includes('attachment-A') && turns.includes('attachment-B'))
    assert.equal(files.length, 1)
    assert.equal(files[0].room, b)
    assert.equal(files[0].body, Buffer.from(sibling).toString('base64'))
  })
  await session(dir, async ({ ask, chat }) => {
    await ask('conversation.open', { id: a }, 'error', 'not_found')
    await ask('turn.trace', { turn_id: 'attachment-A' }, 'error', 'not_found')
    await ask('file.add', { conversation_id: a, path, name, data: 'YQ==' }, 'error', 'not_found')
    const messages = await chat(b, 'survivor', '核對保留的附件。\n@' + other)
    assert(messages.some(m => m.content.includes(sibling)))
    assert(!messages.some(m => m.content.includes('甲行')))
    await ask('conversation.delete', { id: b }, 'ok')
  })
  await persisted(dir, ({ files, rooms, turns }) => {
    assert.deepEqual(files, [])
    assert.deepEqual(rooms, [])
    assert.deepEqual(turns, [])
  })
}

async function speech(dir) {
  const audio = wav.toString('base64')
  const recording = { audio, media_type: 'audio/wav' }
  await session(dir, async ({ ask, form, port }) => {
    const off = await form('voice', {
      voice: { kind: 'off', port }, hearing: { kind: 'off', port },
    })
    assert.equal(off.voice.kind, 'off')
    assert.equal(off.hearing.kind, 'off')
    const before = calls.length
    await ask('speech.get', { text: '禁止朗讀' }, 'error', 'speech_failed')
    await ask('transcript.get', recording, 'error', 'transcript_failed')
    assert.equal(calls.length, before)
    const prefs = await form('voice', {
      voice: { kind: 'openai_compatible', port, voice: '合成音', model: 'synthetic-tts', format: 'wav' },
      hearing: { kind: 'openai_compatible', port, model: 'synthetic-stt', language: 'zh' },
    })
    assert.equal(prefs.voice.port, port)
    assert.equal(prefs.hearing.port, port)
    await form('memory_import', ['不可送入翻譯的合成記憶'])
  })
  await session(dir, async ({ ask, form, port }) => {
    const prefs = await form('voice')
    assert.equal(prefs.voice.kind, 'openai_compatible')
    assert.equal(prefs.hearing.kind, 'openai_compatible')
    assert.equal(prefs.voice.port, port)
    assert.equal(prefs.hearing.port, port)
    const start = calls.length
    await ask('transcript.get', { ...recording, standby: true }, 'error', 'transcript_failed')
    await ask('transcript.get', { ...recording, wake: true }, 'error', 'transcript_failed')
    await ask('speech.get', { text: '　' }, 'error', 'speech_failed')
    assert.equal(calls.length, start)
    assert.deepEqual(await ask('speech.get', { text: '合成試音' }, 'speech'), recording)
    const tts = calls[start]
    assert.equal(tts.url, '/v1/audio/speech')
    assert.deepEqual(tts.body, { model: 'synthetic-tts', voice: '合成音', input: '合成試音', response_format: 'wav' })
    const heard = await ask('transcript.get', recording, 'transcript')
    assert.equal(heard.text, '合成聽寫成功。')
    const stt = calls[start + 1]
    assert.equal(stt.url, '/v1/audio/transcriptions')
    assert.match(stt.type, /^multipart\/form-data; boundary=/)
    assert(stt.body.includes(wav))
    assert(stt.body.includes('filename="speech.wav"'))
    assert(stt.body.includes('name="language"\r\n\r\nzh\r\n'))

    const line = { text: '等我3秒。' }
    const translated = await ask('speech.translate', line, 'speech.translated')
    assert.equal(translated.text, '3秒待ってね。')
    const { messages, tools } = calls[start + 2].body
    assert.equal(messages.length, 2)
    assert.equal(tools, undefined)
    assert.equal(messages[0].role, 'system')
    assert.equal(messages[1].role, 'user')
    assert.deepEqual(JSON.parse(messages[1].content), line)
    assert(!JSON.stringify(messages).includes('不可送入翻譯的合成記憶'))
    assert.equal(calls.length, start + 3)
    assert.deepEqual((await ask('conversation.list')).items, [])
  })
  await persisted(dir, ({ profile, turns }) => {
    assert.deepEqual(turns, [])
    assert(!profile.includes(audio) && !profile.includes('合成聽寫成功') && !profile.includes('3秒待ってね'))
  })
}

async function isolated(name, check) {
  const dir = await mkdtemp(join(parent, 'loki-privacy-'))
  const original = await lstat(dir, { bigint: true })
  try {
    await check(dir)
    if (faults.length) throw faults[0]
    console.log('PASS ' + name)
  } catch (error) {
    process.exitCode = 1
    // Keep output bounded even if an implementation returns a binary field.
    console.error('FAIL ' + name + '\n' + String(faults[0]?.stack ?? error.stack ?? error).slice(0, 880))
  } finally {
    calls.length = 0
    faults.length = 0
    // Delete only the directory created above. Refuse a replaced root.
    const current = await lstat(dir, { bigint: true })
    const full = await realpath(dir)
    assert(!current.isSymbolicLink() && current.isDirectory())
    assert.equal(current.ino, original.ino)
    assert.equal(current.dev, original.dev)
    assert.equal(full, dir)
    assert.equal(dirname(full), parent)
    assert(/^loki-privacy-[A-Za-z0-9]{6}$/.test(basename(full)))
    await rm(dir, { recursive: true, force: false })
  }
}

server.listen(0, loopback)
await once(server, 'listening')
try {
  await isolated('prompt_sync revisions, conflicts and restore', prompts)
  await isolated('stale model settings and preference writes', settings)
  await isolated('knowledge independent of personal memory (' + (packs ? 'bundled games' : 'synthetic, seed off') + ')', knowledge)
  await isolated('Unicode attachment isolation, restart and deletion', attachments)
  await isolated('loopback speech, transcription and translation', speech)
} finally {
  server.closeAllConnections()
  server.close()
}
