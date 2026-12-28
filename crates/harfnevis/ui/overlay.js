import { t, setUi, chosenUi, dirOf, langName } from './i18n.js'

const text = document.getElementById('text')
const line = document.getElementById('line')
const say = (s, hint) => {
  text.textContent = s
  line.dir = dirOf(s)
  text.className = hint ? 'hint' : ''
}

/** Languages and SQL to switch to while speaking. The choice stays for the next time. */
async function modes(current) {
  const { settings, languages } = await (await fetch('/api/state')).json()
  setUi(chosenUi() || (settings.language === 'fa' ? 'fa' : 'en'))
  say(t('listening'), true)
  const all = [...languages.sort(a => (a === 'fa' ? -1 : 0)).map(l => [l, langName(l)]), ...(languages.includes('en') ? [['sql', 'SQL']] : []), ['auto', t('auto')]]
  document.getElementById('modes').replaceChildren(...all.map(([mode, name]) => {
    const b = document.createElement('button')
    b.textContent = name
    b.setAttribute('aria-pressed', mode === current)
    b.onclick = async () => {
      const { settings } = await (await fetch('/api/state')).json()
      settings.dictation.mode = mode
      await fetch('/api/settings', { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(settings) })
    }
    return b
  }))
}

new EventSource('/api/events').onmessage = ({ data }) => {
  const e = JSON.parse(data)
  if (e.type !== 'dictation') return
  if (e.state === 'level') document.body.style.setProperty('--level', e.level)
  if (e.state === 'text' && e.text) say(e.text)
  if (e.state === 'finishing') document.body.className = 'finishing'
  if (e.state === 'listening') { document.body.className = ''; modes(e.mode) }
}
