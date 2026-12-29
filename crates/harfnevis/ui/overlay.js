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
async function language() {
  const { settings } = await (await fetch('/api/state')).json()
  setUi(chosenUi() || (settings.language === 'fa' ? 'fa' : 'en'))
  label('start')
  $('send').title = t('send')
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
    body.className = { listening: 'on', finishing: 'finishing' }[e.state] || ''
    label(e.state === 'listening' ? 'stop' : 'start')
    if (e.state === 'listening') say(t('listening'), true)
  }
}
language()
