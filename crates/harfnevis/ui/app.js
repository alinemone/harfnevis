import { t, ui, setUi, chosenUi, dirOf, langName, date, number, clock } from './i18n.js'
import { Recorder } from './recorder.js'

// ---- small helpers ----

const $ = s => document.querySelector(s)
const view = $('#view')

/** h('button.primary', { onclick }, 'text', node, ...) */
function h(tag, props, ...kids) {
  const [name, ...classes] = tag.split('.')
  const e = document.createElement(name)
  if (classes.length) e.className = classes.join(' ')
  for (const [k, v] of Object.entries(props || {})) {
    if (v === undefined || v === null || v === false) continue
    if (k in e && !k.startsWith('aria') && k !== 'list') e[k] = v
    else e.setAttribute(k, v)
  }
  e.append(...kids.flat(Infinity).filter(k => k !== null && k !== undefined && k !== false))
  return e
}

const ICONS = {
  mic: '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/>',
  stop: '<rect x="7" y="7" width="10" height="10" rx="2" fill="currentColor"/>',
  archive: '<path d="M4 6h16M4 12h16M4 18h10"/>',
  gear: '<path d="M4 7h10M18 7h2M4 17h2M10 17h10"/><circle cx="16" cy="7" r="2"/><circle cx="8" cy="17" r="2"/>',
  search: '<circle cx="11" cy="11" r="6"/><path d="m20 20-4.5-4.5"/>',
  copy: '<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>',
  file: '<path d="M12 16V4M7 9l5-5 5 5M4 20h16"/>',
  pen: '<path d="m4 20 1-4L16 5l3 3L8 19z"/>',
  trash: '<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/>',
  again: '<path d="M4 12a8 8 0 1 1 2.5 5.8M4 20v-5h5"/>',
  down: '<path d="M12 4v12M7 11l5 5 5-5M4 20h16"/>',
}
function icon(name) {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  s.setAttribute('viewBox', '0 0 24 24')
  s.setAttribute('aria-hidden', 'true')
  s.innerHTML = ICONS[name] // fixed strings above
  return s
}
const iconButton = (name, label, onclick, cls = 'quiet') => h(`button.icon.${cls}`, { onclick, title: label, 'aria-label': label }, icon(name))

let toastTimer
function toast(text) {
  $('#toast').textContent = text
  $('#toast').classList.add('on')
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => $('#toast').classList.remove('on'), 2500 + text.length * 40)
}

async function api(path, method = 'GET', body) {
  const json = body !== undefined && !(body instanceof FormData)
  let r
  try {
    r = await fetch(path, { method, body: json ? JSON.stringify(body) : body, headers: json ? { 'Content-Type': 'application/json' } : {} })
  } catch { throw new Error(t('lost')) }
  const data = await r.json().catch(() => ({}))
  if (r.status === 401) showLogin()
  if (!r.ok) throw Object.assign(new Error(data.error?.message || r.statusText), { status: r.status })
  return data
}
/** Runs an action of the user and shows what went wrong. */
const act = f => async (...a) => { try { return await f(...a) } catch (e) { toast(e.message) } }

async function copy(text) {
  try { await navigator.clipboard.writeText(text) } catch {
    // http pages have no clipboard API
    const a = h('textarea', { value: text })
    document.body.append(a)
    a.select()
    document.execCommand('copy')
    a.remove()
  }
  toast(t('copied'))
}

// ---- state and navigation ----

let S = null // GET /api/state
let on = {} // what the open page does with server events
let leave = null // cleans up the open page
const progress = new Map() // item id -> 0..1
const installs = new Map() // model id -> 0..1

const local = ['localhost', '127.0.0.1', '[::1]'].includes(location.hostname)

function nav() {
  const at = location.hash.split('/')[1] || ''
  const link = (to, ic, text, current) => h('a', { href: '#/' + to, 'aria-current': current ? 'page' : null }, icon(ic), text)
  $('#nav').replaceChildren(
    h('div.brand', null, h('img', { src: 'icon.svg', alt: '' }), t('name')),
    link('', 'mic', t('speak'), at === ''),
    link('archive', 'archive', t('archive'), at === 'archive' || at === 'item'),
    link('settings', 'gear', t('settings'), at === 'settings'),
    h('button.quiet.lang', { lang: ui === 'fa' ? 'en' : 'fa', onclick: () => { setUi(ui === 'fa' ? 'en' : 'fa', true); route() } }, t('other')),
  )
}

function show(...nodes) { view.replaceChildren(...nodes) }

async function route() {
  leave?.()
  leave = null
  on = {}
  nav()
  if (!S) return
  if (!S.ready) return setup()
  const [, page, id, at] = location.hash.split('/')
  window.scrollTo(0, 0)
  if (page === 'archive') await archive()
  else if (page === 'item') await itemPage(+id, at === undefined ? null : +at)
  else if (page === 'settings') settings()
  else speak()
}
window.addEventListener('hashchange', act(route))

function listen() {
  const es = new EventSource('/api/events')
  let broken = false
  es.onerror = () => { broken = true }
  es.onopen = () => { if (broken) { broken = false; act(refresh)() } }
  es.onmessage = ({ data }) => {
    const e = JSON.parse(data)
    if (e.type === 'reload') return act(refresh)()
    if (e.type === 'progress') progress.set(e.id, e.done)
    if (e.type === 'item' && e.item.status !== 'working') progress.delete(e.item.id)
    if (e.type === 'settings') S.settings = e.settings
    if (e.type === 'notice') toast(e.text)
    if (e.type === 'update') { S.update = e.version; toast(t('s_update') + ' ' + e.version) }
    if (e.type === 'install') installs.set(e.id, e.done / e.total)
    if (e.type === 'install_failed') { installs.delete(e.id); toast(e.error) }
    if (e.type === 'installed') { installs.delete(e.id); toast(t('installed')); act(refresh)() }
    on[e.type]?.(e)
  }
}
/** Loads the state again and rebuilds the page, unless that would interrupt the user. */
async function refresh() {
  S = await api('/api/state')
  if (!recorder && !document.activeElement?.matches('input, textarea')) await route()
}

// ---- first start ----

function showLogin() {
  S = null
  const key = h('input', { type: 'password', autocomplete: 'current-password', required: true, 'aria-label': t('key'), placeholder: t('key') })
  const submit = act(async e => {
    e.preventDefault()
    const r = await fetch('/api/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ key: key.value }) })
    if (!r.ok) return toast(t('bad_key'))
    await boot()
  })
  show(h('form.gate', { onsubmit: submit }, h('img', { src: 'icon.svg', alt: '' }), h('h1', null, t('name')), key, h('button.primary', null, t('login'))))
  key.focus()
}

function languageSelect(codes, value, first) {
  const s = h('select', { 'aria-label': t('language') }, first && h('option', { value: first[0] }, first[1]),
    codes.map(c => [c, langName(c)]).sort((a, b) => a[1].localeCompare(b[1], ui)).map(([c, n]) => h('option', { value: c }, n)))
  s.value = value
  if (s.selectedIndex < 0) s.selectedIndex = 0
  return s
}
const allLanguages = () => [...new Set(S.models.flatMap(m => m.id.split('-')))]

function installer(select, chosen = () => {}) {
  const bar = h('div.bar', { hidden: true }, h('i'))
  const button = h('button.primary', null, icon('down'), t('install'))
  const paint = () => {
    const [p] = installs.values()
    bar.hidden = p === undefined
    button.disabled = p !== undefined
    button.lastChild.textContent = p === undefined ? t('install') : `${t('installing')} ${number(Math.round(p * 100))}${ui === 'fa' ? '٪' : '%'}`
    bar.firstChild.style.width = (p || 0) * 100 + '%'
  }
  button.onclick = act(async () => { const { id } = await api('/api/models/' + select.value, 'POST'); installs.set(id, 0); paint(); await chosen(select.value) })
  on.install = on.install_failed = paint
  paint()
  return [button, bar]
}

function setup() {
  const select = languageSelect(allLanguages(), ui)
  // Knowing the language beats detecting it: what is chosen here becomes the setting.
  const [button, bar] = installer(select, async language => { S.settings = await api('/api/settings', 'PUT', { ...S.settings, language }); followLanguage() })
  show(h('div.gate', null, h('img', { src: 'icon.svg', alt: '' }), h('h1', null, t('setup')), h('p.dim', null, t('setup_hint')), select, button, bar))
}

// ---- speak ----

let recorder = null
const joinWords = ws => ws.map(w => (w.join ? '' : ' ') + w.text).join('')

function waves(canvases) {
  const past = new Array(48).fill(0)
  const draw = () => {
    const color = getComputedStyle(view).getPropertyValue('color')
    for (const c of canvases) {
      const ratio = devicePixelRatio || 1
      c.width = c.clientWidth * ratio
      c.height = c.clientHeight * ratio
      const g = c.getContext('2d')
      g.fillStyle = color
      const step = 7 * ratio
      for (let i = 0; i * step < c.width && i < past.length; i++) {
        const tall = Math.max(3 * ratio, past[i] * c.height)
        g.globalAlpha = 0.65 * (1 - i / past.length) + 0.1
        g.beginPath()
        g.roundRect(i * step, (c.height - tall) / 2, 3 * ratio, tall, 2 * ratio)
        g.fill()
      }
    }
  }
  return { draw, push(level) { past.unshift(level); past.pop(); draw() } }
}

function speak() {
  // Every recording is a piece of text of its own, which can be corrected in place, also while speaking.
  let take = null, lastItem = null, spoken = ''
  const open = h('span.open'), hint = h('p.hint', null, t(local ? 'speak_hint' : 'speak_hint_remote'), ' ', t('speak_edit'))
  const paper = h('div.paper', null, hint, open)
  const takes = () => [...paper.querySelectorAll('.take')]
  const allText = () => takes().map(x => x.textContent.trim()).filter(Boolean).join('\n')

  function newTake() {
    const e = h('span.take', { spellcheck: false, role: 'textbox', 'aria-multiline': 'true', 'aria-label': t('edit') })
    e.setAttribute('contenteditable', 'plaintext-only')
    if (e.contentEditable !== 'plaintext-only') e.contentEditable = 'true'
    e.oninput = () => { e.edited = true }
    e.onblur = () => keep(e)
    if (takes().length) open.before('\n')
    open.before(e)
    return e
  }
  /** Corrections also go to the archive. */
  const keep = act(async e => {
    if (!e.edited || !e.item) return
    e.edited = false
    await api(`/api/items/${e.item}/text`, 'PUT', { text: e.textContent })
    e.corrected = true
    toast(t('saved'))
  })
  const select = languageSelect(S.languages, S.settings.language, ['auto', t('auto')])
  const status = h('span.dim.small.grow', { role: 'status' })
  const link = h('a.button.quiet', { hidden: true }, t('open_item'))
  const mic = h('button.mic', { 'aria-label': t('start'), title: t('start') }, icon('mic'))
  const [a, b] = [h('canvas'), h('canvas')]
  const wave = waves([a, b])

  const paint = () => {
    const text = allText()
    hint.hidden = !!(text || open.textContent || recorder)
    // Before the first word: the side the chosen language starts from.
    paper.dir = hint.hidden ? dirOf(text + open.textContent, spoken || (select.value === 'auto' ? '' : select.value)) : document.documentElement.dir
    link.hidden = !lastItem
    if (lastItem) link.href = '#/item/' + lastItem
    if (!paper.contains(document.activeElement)) paper.scrollTop = paper.scrollHeight
  }
  const recording = isOn => {
    mic.classList.toggle('on', isOn)
    mic.replaceChildren(icon(isOn ? 'stop' : 'mic'))
    mic.title = t(isOn ? 'stop' : 'start')
    mic.setAttribute('aria-label', mic.title)
    select.disabled = isOn
    if (!isOn) mic.style.setProperty('--level', 0)
  }
  const ended = message => {
    recorder = null
    open.textContent = ''
    mic.disabled = false
    recording(false)
    status.textContent = message || ''
    paint()
  }

  async function begin() {
    mic.disabled = true
    take = newTake()
    spoken = ''
    lastItem = null
    recorder = new Recorder({
      lang: select.value,
      native: S.desktop,
      level(x) { wave.push(x); mic.style.setProperty('--level', x) },
      event(e) {
        if (e.type === 'ready') spoken = e.lang
        else if (e.type === 'commit') {
          const more = joinWords(e.words)
          // Added at the end, so that the cursor of someone correcting stays where it is.
          take.append(take.textContent ? more : more.trimStart())
          open.textContent = ''
        } else if (e.type === 'replace') { if (!take.edited) take.textContent = joinWords(e.words).trimStart() }
        else if (e.type === 'partial') open.textContent = take.textContent ? joinWords(e.words) : joinWords(e.words).trimStart()
        else if (e.type === 'done') {
          take.item = lastItem = e.item
          if (document.activeElement !== take) keep(take)
          return ended()
        }
        else if (e.type === 'error') return ended(e.message)
        paint()
      },
      lost: () => ended(t('lost')),
    })
    try { await recorder.start() } catch (e) {
      const why = !window.isSecureContext ? 'mic_https' : e.name === 'NotAllowedError' ? 'mic_denied' : e.name === 'NotFoundError' ? 'mic_missing' : null
      return ended(why ? t(why) : e.message)
    }
    mic.disabled = false
    status.textContent = t('listening')
    recording(true)
    paint()
  }
  mic.onclick = () => {
    if (!recorder) return begin()
    recorder.stop()
    mic.disabled = true
    status.textContent = t('finishing')
  }
  leave = () => { takes().forEach(keep); recorder?.stop(); recorder = null }

  show(
    h('section.card.stage', null,
      h('div.top', null, select, status, link,
        iconButton('copy', t('copy'), () => allText() && copy(allText())),
        iconButton('trash', t('clear'), () => {
          paper.replaceChildren(hint, open)
          open.textContent = ''
          lastItem = null
          if (recorder) take = newTake()
          paint()
        })),
      paper,
      h('div.deck', null, a, mic, b)),
    h('div.row.under', null, fileButton(), h('span.dim.small.hover', null, t('files_hint'))),
  )
  wave.draw()
  paint()
}

// ---- files ----

function fileButton() {
  const input = h('input', { type: 'file', multiple: true, hidden: true, accept: S.extensions.map(e => '.' + e).join(',') + ',audio/*,video/*', onchange: () => send(input.files) })
  return h('button', { onclick: () => input.click() }, icon('file'), t('files'), input)
}

const send = act(async files => {
  files = [...files]
  const bad = files.find(f => !S.extensions.includes(f.name.split('.').pop().toLowerCase()))
  if (bad) throw new Error(t('unsupported', bad.name))
  if (!files.length) return
  toast(t('uploading'))
  const form = new FormData()
  form.append('lang', S.settings.language)
  for (const f of files) form.append('file', f)
  const items = await api('/api/items', 'POST', form)
  if (!recorder) location.hash = items.length === 1 ? '#/item/' + items[0].id : '#/archive'
})

let dragging = 0
const hasFiles = e => S?.ready && e.dataTransfer?.types.includes('Files')
addEventListener('dragenter', e => { if (hasFiles(e)) { dragging++; $('#drop').textContent = t('drop'); $('#drop').hidden = false } })
addEventListener('dragleave', e => { if (hasFiles(e) && --dragging <= 0) { dragging = 0; $('#drop').hidden = true } })
addEventListener('dragover', e => { if (hasFiles(e)) e.preventDefault() })
addEventListener('drop', e => { if (hasFiles(e)) { e.preventDefault(); dragging = 0; $('#drop').hidden = true; send(e.dataTransfer.files) } })

// ---- archive ----

const busy = s => ['queued', 'working', 'importing'].includes(s)

function progressBar(item) {
  const p = progress.get(item.id)
  return h(p === undefined ? 'div.bar.wait' : 'div.bar', { role: 'progressbar', 'aria-label': t(item.status) }, h('i', { style: p === undefined ? '' : `width:${p * 100}%` }))
}

function entry(i) {
  const facts = [t(i.kind), i.duration ? clock(i.duration) : '', date(i.created)].filter(Boolean).join(' · ')
  return h('li', { id: 'i' + i.id }, h('a.entry', { href: '#/item/' + i.id },
    h('div.title', null, h('b', { dir: dirOf(i.title) }, i.title), h('span.dim.small', null, facts)),
    busy(i.status) ? [h('span.dim.small', null, t(i.status)), progressBar(i)]
      : i.status === 'error' ? h('p.danger', { dir: 'auto' }, `${t('error')}: ${i.error}`) : h('p', { dir: dirOf(i.preview, i.preview && i.lang) }, i.preview || t('no_speech'))))
}

function marked(text, query) {
  // The server matches loosely (letters, half-spaces); mark what matches literally.
  const words = query.trim().split(/\s+/).map(w => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/[یي]/g, '[یي]').replace(/[کك]/g, '[کك]'))
  const p = h('p', { dir: dirOf(text) })
  for (const [i, part] of text.split(new RegExp(`(${words.join('|')})`, 'gi')).entries()) p.append(i % 2 ? h('mark', null, part) : part)
  return p
}

async function archive() {
  let list = await api('/api/items')
  const ul = h('ul.list'), more = h('button', null, t('more'))
  const input = h('input', { type: 'search', placeholder: t('search'), 'aria-label': t('search'), autocomplete: 'off' })
  const paint = () => {
    ul.replaceChildren(...list.map(entry))
    if (!list.length) ul.replaceChildren(h('li.empty', null, t('empty')))
  }
  more.hidden = list.length < 50
  more.onclick = act(async () => {
    const next = await api('/api/items?before=' + list.at(-1).id)
    list = list.concat(next)
    more.hidden = next.length < 50
    paint()
  })
  let timer, asked = 0
  input.oninput = () => {
    clearTimeout(timer)
    timer = setTimeout(act(async () => {
      const q = input.value, mine = ++asked
      if (!q.trim()) { more.hidden = list.length < 50; return paint() }
      const hits = await api('/api/search?q=' + encodeURIComponent(q))
      if (mine !== asked) return
      more.hidden = true
      ul.replaceChildren(...hits.map(x => h('li', null, h('a.entry', { href: `#/item/${x.item}/${x.start}` },
        h('div.title', null, h('b', { dir: dirOf(x.title) }, x.title), h('span.dim.small', null, clock(x.start))), marked(x.text, q)))))
      if (!hits.length) ul.replaceChildren(h('li.empty', null, t('no_hits')))
    }), 180)
  }
  const searching = () => !!input.value.trim()
  on.item = ({ item }) => {
    const at = list.findIndex(i => i.id === item.id)
    if (at < 0) list.unshift(item)
    else list[at] = item
    if (!searching()) at < 0 ? paint() : $('#i' + item.id)?.replaceWith(entry(item))
  }
  on.deleted = ({ id }) => { list = list.filter(i => i.id !== id); if (!searching()) paint() }
  on.progress = ({ id }) => { const i = list.find(i => i.id === id); if (i && !searching()) $('#i' + id)?.replaceWith(entry(i)) }
  paint()
  show(h('div.head', null, h('h1', null, t('archive')), fileButton()), h('div.search', null, icon('search'), input), ul, h('div.row.under', null, more))
}

// ---- one transcript ----

async function itemPage(id, at) {
  let data
  try { data = await api('/api/items/' + id) } catch (e) {
    if (e.status !== 404) throw e
    return show(h('p.empty', null, t('not_found')))
  }
  const { item } = data
  const body = h('div'), title = h('h1', { dir: dirOf(item.title) }, item.title)
  let player = null

  const rename = act(async () => {
    const input = h('input.grow', { value: item.title, 'aria-label': t('rename'), dir: 'auto' })
    const done = act(async save => {
      if (save && input.value.trim() && input.value !== item.title) {
        await api('/api/items/' + id, 'PATCH', { title: input.value })
        title.textContent = item.title = input.value.trim()
        title.dir = dirOf(item.title)
      }
      input.replaceWith(title)
    })
    input.onkeydown = e => { if (e.key === 'Enter') input.blur(); if (e.key === 'Escape') { input.onblur = null; done(false) } }
    input.onblur = () => done(true)
    title.replaceWith(input)
    input.select()
  })

  function segment(s, n) {
    const words = s.words.length
      ? s.words.map(w => { const e = h('span.w', { onclick: () => seek(w.start) }, w.text); e.from = w.start; e.to = w.end; return [w.join ? '' : ' ', e] })
      : s.text
    const text = h('div.text', null, words)
    const edit = iconButton('pen', t('edit'), () => {
      const box = h('textarea', { value: s.text, rows: Math.ceil(s.text.length / 60) + 1, 'aria-label': t('edit') })
      const close = () => row.replaceWith(row = segment(s, n))
      const save = act(async () => {
        const value = box.value.split(/\s+/).filter(Boolean).join(' ')
        if (value !== s.text) { await api(`/api/items/${id}/segments/${n}`, 'PATCH', { text: value }); s.text = value; s.words = [] }
        close()
      })
      box.onkeydown = e => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); save() } if (e.key === 'Escape') close() }
      row.replaceChildren(h('span'), h('div', null, box, h('div.row', null, h('button.primary', { onclick: save }, t('save')), h('button.quiet', { onclick: close }, t('cancel')))), h('span'))
      box.focus()
    }, 'quiet.edit')
    let row = h(s.para ? 'div.seg.para' : 'div.seg', null, h('button.quiet.stamp', { onclick: () => seek(s.start), dir: 'ltr' }, h('time', null, clock(s.start))), text, edit)
    row.from = s.start
    row.to = s.end
    return row
  }

  const seek = x => { if (player) { player.currentTime = x; player.play().catch(() => {}) } }
  const follow = () => {
    const now = player.currentTime
    for (const e of body.querySelectorAll('.seg, .w')) {
      const is = now >= e.from && now < e.to
      if (is && !e.classList.contains('now') && e.matches('.seg') && !player.paused) e.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
      e.classList.toggle('now', is)
    }
  }

  const facts = h('p.dim.small')
  function paint() {
    const { segments } = data
    facts.textContent = [t(item.kind), item.lang && item.status === 'done' ? langName(item.lang) : '', item.duration ? clock(item.duration) : '', date(item.created)].filter(Boolean).join(' · ')
    if (busy(item.status)) return body.replaceChildren(h('div.card', null, h('span', null, t(item.status)), progressBar(item)))
    const again = item.has_media && h('button', { onclick: act(async () => api(`/api/items/${id}/retry`, 'POST', { lang: S.settings.language })) }, icon('again'), t('retry'))
    if (item.status === 'error') return body.replaceChildren(h('div.card', null, h('p.danger', { dir: 'auto' }, item.error), h('div.row', null, again)))
    if (item.has_media) {
      player = h('audio', { controls: true, preload: 'metadata', src: `/api/items/${id}/media` })
      player.ontimeupdate = follow
    }
    const formats = ['txt', 'srt', 'vtt', 'json'].map(f => h('a.button.quiet', { href: `/api/items/${id}/export/${f}`, download: '' }, f.toUpperCase()))
    body.replaceChildren(
      ...(player ? [h('div.player', null, player)] : []),
      segments.length ? h('div.card.segments', { dir: dirOf(segments.map(s => s.text).join(' '), item.lang) }, segments.map(segment)) : h('p.empty', null, t('no_speech')),
      h('div.row.under', null, h('button.primary', { onclick: () => copy(segments.map((s, i) => (i ? (s.para ? '\n\n' : ' ') : '') + s.text).join('')) }, icon('copy'), t('copy')),
        h('span.dim.small', null, t('download')), formats, h('span.grow'), again))
    if (at !== null) {
      const target = [...body.querySelectorAll('.seg')].findLast(e => e.from <= at + 0.05)
      target?.scrollIntoView({ block: 'center' })
      target?.classList.add('now')
      if (player) player.onloadedmetadata = () => { player.currentTime = at }
    }
  }

  on.item = act(async e => {
    if (e.item.id !== id) return
    const was = item.status
    Object.assign(item, e.item)
    if (was !== item.status) { data = { item, segments: (await api('/api/items/' + id)).segments }; paint() }
  })
  on.progress = e => { if (e.id === id && busy(item.status)) paint() }
  on.deleted = e => { if (e.id === id) location.hash = '#/archive' }

  show(
    h('p', null, h('a', { href: '#/archive' }, t('back'))),
    h('div.head', null, title, iconButton('pen', t('rename'), rename),
      iconButton('trash', t('remove'), act(async () => { if (confirm(t('remove_ask'))) await api('/api/items/' + id, 'DELETE') }))),
    facts,
    body)
  paint()
}

// ---- settings ----

const hotkeyName = key => (key.startsWith('Mouse') ? t(key) : key)

function settings() {
  const s = S.settings
  const save = act(async change => {
    S.settings = await api('/api/settings', 'PUT', { ...S.settings, ...change })
    toast(t('saved'))
  })
  const dictate = change => save({ dictation: { ...S.settings.dictation, ...change } })
  const check = (value, label, hint, onchange) => h('label.check', null, h('input', { type: 'checkbox', checked: value, onchange: e => onchange(e.target.checked) }), h('span', null, label, hint && h('span.dim.small', { style: 'display:block' }, hint)))
  const card = (title, hint, ...rest) => h('section.card', null, h('div', null, h('h2', null, title), hint && h('p.dim.small', null, hint)), ...rest)

  const lang = languageSelect(S.languages, s.language, ['auto', t('auto')])
  lang.onchange = () => save({ language: lang.value })

  const vocab = h('textarea', { rows: 4, value: s.vocabulary.join('\n'), dir: 'auto', 'aria-label': t('s_vocab'), onchange: () => save({ vocabulary: vocab.value.split('\n') }) })

  const rules = h('div.models')
  const setRules = async list => { await save({ replace: list }); paintRules() }
  const paintRules = () => {
    const list = S.settings.replace
    const row = (r, i) => {
      const from = h('input', { value: r.from, dir: 'auto', placeholder: t('s_say'), 'aria-label': t('s_say') })
      const to = h('textarea.grow', { value: r.to, dir: 'auto', rows: Math.min(5, r.to.split('\n').length), placeholder: t('s_write'), 'aria-label': t('s_write') })
      const done = () => {
        if (!from.value.trim() || !to.value || (from.value === r.from && to.value === r.to)) return
        const next = { from: from.value.trim(), to: to.value }
        setRules(i < 0 ? [...list, next] : list.map((x, k) => (k === i ? next : x)))
      }
      from.onchange = to.onchange = done
      return h('div.row.rule', null, from, h('span.dim', null, ui === 'fa' ? '←' : '→'), to, i >= 0 && iconButton('trash', t('remove'), () => setRules(list.filter((_, k) => k !== i))))
    }
    rules.replaceChildren(...list.map(row), row({ from: '', to: '' }, -1))
  }
  paintRules()

  const have = S.models.filter(m => m.installed)
  const missing = allLanguages().filter(l => !S.languages.includes(l))
  const more = languageSelect(missing, '')
  const [button, bar] = installer(more)
  const models = h('div.models', null, have.map(m => h('div.row', null, h('span.grow', null, m.id.split('-').map(langName).join(ui === 'fa' ? '، ' : ', ')),
    have.length > 1 && iconButton('trash', t('remove'), act(async () => { await api('/api/models/' + m.id, 'DELETE'); await refresh() })))))

  const watches = h('div.models')
  const paintWatch = () => watches.replaceChildren(...S.settings.watch.map((w, i) => h('div.row', null, h('code.grow', null, w.dir), h('span.dim.small', null, w.formats.join(', ').toUpperCase()),
    iconButton('trash', t('remove'), async () => { await save({ watch: S.settings.watch.filter((_, k) => k !== i) }); paintWatch() }))))
  paintWatch()
  const dir = h('input.grow', { dir: 'ltr', placeholder: t('s_watch_path'), 'aria-label': t('s_watch_path'), required: true })
  const format = h('select', { 'aria-label': t('download') }, [['txt'], ['srt'], ['txt', 'srt']].map(f => h('option', { value: f.join() }, f.join(' + ').toUpperCase())))
  const watchForm = h('form.row', { onsubmit: async e => {
    e.preventDefault()
    await save({ watch: [...S.settings.watch, { dir: dir.value.trim(), formats: format.value.split(',') }] })
    if (S.settings.watch.some(w => w.dir === dir.value.trim())) dir.value = ''
    paintWatch()
  } }, dir, format, h('button', null, t('add')))

  const MOUSE = { 1: 'MouseMiddle', 3: 'MouseBack', 4: 'MouseForward' }
  /** A box that takes the keys or mouse button pressed in it. */
  const hotkeyBox = (value, chosen) => {
    const set = v => { box.value = hotkeyName(v); if (v !== value) chosen(value = v) }
    const mouse = e => {
      if (!MOUSE[e.button]) return
      e.preventDefault() // no scrolling circle, no going back
      if (e.type === 'mouseup') set(MOUSE[e.button]) // once released: from then on the button is ours
    }
    const box = h('input.hotkey', { value: value && hotkeyName(value), readOnly: true, placeholder: t('s_hotkey_new'), 'aria-label': t('s_hotkey'), onmousedown: mouse, onmouseup: mouse, onauxclick: mouse, onkeydown: e => {
      if (e.key === 'Tab') return
      e.preventDefault()
      if (['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) return
      const keys = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Super', e.code.replace(/^Key|^Digit/, '')].filter(Boolean)
      if (keys.length < 2 && !/^F\d+$/.test(e.code)) return // a plain letter would be lost for typing
      set(keys.join('+'))
    } })
    return box
  }
  const modeSelect = (value, chosen) => {
    const m = languageSelect(S.languages, '', ['', t('s_mode_same')])
    m.value = value
    m.onchange = () => chosen(m.value)
    return m
  }
  const shortcuts = h('div.models')
  const setShortcuts = async list => { await dictate({ shortcuts: list }); paintShortcuts() }
  const paintShortcuts = () => {
    const list = S.settings.dictation.shortcuts
    const change = (i, c) => setShortcuts(list.map((x, k) => (k === i ? { ...x, ...c } : x)))
    shortcuts.replaceChildren(...list.map((x, i) => h('div.row', null, hotkeyBox(x.hotkey, hotkey => change(i, { hotkey })), modeSelect(x.mode, mode => change(i, { mode })),
      iconButton('trash', t('remove'), () => setShortcuts(list.filter((_, k) => k !== i))))),
    h('div.row', null, hotkeyBox('', hotkey => setShortcuts([...list, { hotkey, mode: '' }])), h('span.dim.small', null, t('s_hotkey_more'))))
  }
  paintShortcuts()

  show(h('div.head', null, h('h1', null, t('settings'))), h('div.set', null,
    S.desktop && card(t('s_dict'), t('s_dict_hint'),
      h('div.row', null, hotkeyBox(s.dictation.hotkey, hotkey => dictate({ hotkey })), modeSelect(s.dictation.mode, mode => dictate({ mode }))),
      h('p.dim.small', null, t('s_hotkey_hint')), shortcuts,
      check(s.dictation.hold, t('s_hold'), null, v => dictate({ hold: v })),
      check(s.dictation.paste, t('s_paste'), t('s_paste_hint'), v => dictate({ paste: v })),
      check(s.dictation.commands, t('s_commands'), t('s_commands_hint'), v => dictate({ commands: v })),
      check(s.dictation.bar, t('s_bar'), t('s_bar_hint'), v => dictate({ bar: v })),
      check(s.dictation.save, t('s_dict_save'), null, v => dictate({ save: v }))),
    card(t('s_lang'), t('s_lang_hint'), h('div', null, lang)),
    card(t('s_vocab'), t('s_vocab_hint'), vocab),
    card(t('s_rules'), t('s_rules_hint'), rules),
    card(t('s_models'), null, models, missing.length > 0 && h('div.row', null, h('span', null, t('s_add')), more, button), bar),
    card(t('s_watch'), t('s_watch_hint'), watches, watchForm),
    card(t('archive'), null, check(s.keep_audio, t('s_keep'), t('s_keep_hint'), v => save({ keep_audio: v }))),
    card(t('s_api'), t('s_api_hint'), h('div.row', null, h('code', null, location.origin + '/v1'), iconButton('copy', t('copy'), () => copy(location.origin + '/v1')))),
    S.update && h('section.card', null, h('div.row', null, h('b.grow', null, t('s_update'), ' ', h('bdi', null, S.update)), h('button.primary', { onclick: act(async () => { toast(t('updating')); await api('/api/desktop/update', 'POST') }) }, icon('down'), t('install')))),
    h('p.dim.small', null, `${t('name')} · ${t('version')} `, h('bdi', null, S.version))))
}

// ---- start ----

/** Until the user picks a language for the interface, it follows the spoken one. */
function followLanguage() {
  if (!chosenUi() && S.settings.language === 'fa' && ui !== 'fa') { setUi('fa'); nav() }
}

let listening = false
async function boot() {
  S = await api('/api/state')
  followLanguage()
  if (!listening) { listen(); listening = true }
  await route()
}
setUi(ui)
nav()
boot().catch(e => { if (e.status !== 401) show(h('p.empty', null, e.message)) })
