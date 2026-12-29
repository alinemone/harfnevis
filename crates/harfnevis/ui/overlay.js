import { t, setUi, chosenUi, dirOf, langName } from './i18n.js'

const $ = id => document.getElementById(id)
const line = $('text'), words = line.firstElementChild, body = document.body

function say(s, hint) {
  words.textContent = s
  words.className = hint ? 'hint' : ''
  line.dir = dirOf(s)
  line.classList.add('short')
  line.classList.toggle('short', words.offsetWidth <= line.clientWidth)
}
const state = async () => (await fetch('/api/state')).json()
const command = name => fetch('/api/desktop/' + name, { method: 'POST' })
const label = key => { $('mic').title = t(key) }
async function change(what) {
  const { settings } = await state()
  Object.assign(settings.dictation, what)
  await fetch('/api/settings', { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(settings) })
}
async function language() {
  const { settings } = await state()
  setUi(chosenUi() || (settings.language === 'fa' ? 'fa' : 'en'))
  label('start')
  $('send').title = t('send')
}

/** idle, on (listening), finishing, after (just stopped: send is still there), menu */
let now = 'idle', timer
function show(what) {
  now = what
  body.className = what
  clearTimeout(timer)
  if (what === 'after' || what === 'menu') timer = setTimeout(rest, 7000)
}
function rest() {
  if (now !== 'after' && now !== 'menu') return
  show('idle')
  command('idle')
}

async function menu() {
  if (now === 'on' || now === 'finishing') return
  const { settings, languages } = await state()
  const button = (text, title, click, cls = '') => {
    const b = document.createElement('button')
    Object.assign(b, { textContent: text, title, className: cls, onclick: click })
    return b
  }
  const mode = settings.dictation.mode || settings.language
  const modes = [...languages.slice(0, 3).map(l => [l, langName(l)]), ['auto', t('auto')]].map(([m, name]) => {
    const b = button(name, name, () => { change({ mode: m }); rest() })
    b.setAttribute('aria-pressed', m === mode)
    return b
  })
  $('menu').replaceChildren(...modes, button('⚙', t('settings'), () => { command('open'); rest() }, 'icon end'), button('✕', t('close_bar'), () => change({ bar: false }), 'icon'))
  show('menu')
  command('menu')
}

// The whole bar can be dragged, buttons too: it is a click only when the mouse stayed in place.
let from = null, dragged = false
addEventListener('mousedown', e => { if (e.button === 0) { from = [e.screenX, e.screenY]; dragged = false } })
addEventListener('mousemove', e => {
  if (!from || Math.hypot(e.screenX - from[0], e.screenY - from[1]) < 5) return
  from = null
  dragged = true
  window.__TAURI_INTERNALS__?.invoke('plugin:window|start_dragging', { label: 'overlay' })
})
addEventListener('mouseup', () => { from = null })
addEventListener('click', e => { if (dragged) { dragged = false; e.stopPropagation() } }, true)
addEventListener('contextmenu', e => { e.preventDefault(); now === 'menu' ? rest() : menu() })
$('mic').onclick = () => command('toggle')
$('send').onclick = () => { command('send'); if (now === 'after') rest() }

new EventSource('/api/events').onmessage = ({ data }) => {
  const e = JSON.parse(data)
  if (e.type === 'settings') return language()
  if (e.type !== 'dictation') return
  if (e.state === 'level') body.style.setProperty('--level', e.level.toFixed(2))
  else if (e.state === 'text') { if (e.text) say(e.text) }
  else {
    show({ listening: 'on', finishing: 'finishing' }[e.state] || 'after')
    label(e.state === 'listening' ? 'stop' : 'start')
    if (e.state === 'listening') say(t('listening'), true)
  }
}
language()
