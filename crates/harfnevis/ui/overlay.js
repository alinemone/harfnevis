import { t, setUi, chosenUi, dirOf } from './i18n.js'

const $ = id => document.getElementById(id)
const line = $('text'), words = line.firstElementChild, body = document.body

function say(s, hint) {
  words.textContent = s
  words.className = hint ? 'hint' : ''
  line.dir = dirOf(s)
  line.classList.add('short')
  line.classList.toggle('short', words.offsetWidth <= line.clientWidth)
}
const state = async () => (await (await fetch('/api/state')).json()).settings
async function language() {
  const settings = await state()
  fold(settings.dictation.minimized)
  setUi(chosenUi() || (settings.language === 'fa' ? 'fa' : 'en'))
  label('start')
  $('send').title = t('send')
}
function fold(on) {
  body.classList.toggle('folded', on)
  $('fold').title = t(on ? 'unfold' : 'fold')
  $('fold').onclick = async () => {
    fold(!on)
    const settings = await state()
    settings.dictation.minimized = !on
    await fetch('/api/settings', { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(settings) })
  }
}
const label = key => { $('mic').title = t(key) }
const command = name => () => fetch('/api/dictation/' + name, { method: 'POST' })
$('mic').onclick = command('toggle')
$('send').onclick = command('send')

new EventSource('/api/events').onmessage = ({ data }) => {
  const e = JSON.parse(data)
  if (e.type === 'settings') return language()
  if (e.type !== 'dictation') return
  if (e.state === 'level') body.style.setProperty('--level', e.level.toFixed(2))
  else if (e.state === 'text') { if (e.text) say(e.text) }
  else {
    body.classList.toggle('on', e.state === 'listening')
    body.classList.toggle('finishing', e.state === 'finishing')
    label(e.state === 'listening' ? 'stop' : 'start')
    if (e.state === 'listening') say(t('listening'), true)
  }
}
language()
