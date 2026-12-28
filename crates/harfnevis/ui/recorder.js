/** Microphone -> server (/live), as mono 16 kHz float samples. */
export class Recorder {
  constructor({ lang, native, level, event, lost }) {
    // native: the desktop app itself listens and sends levels along with the text
    Object.assign(this, { lang, native, level, event, lost, ended: false })
  }

  async start() {
    if (this.native) return this.connect()
    if (!navigator.mediaDevices) throw new Error('no microphone access')
    try {
      this.stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true } })
      this.ctx = new AudioContext({ sampleRate: 16000 })
      await this.ctx.audioWorklet.addModule('tap.js')
      this.node = new AudioWorkletNode(this.ctx, 'tap')
      await this.connect()
    } catch (e) {
      this.ended = true
      this.release()
      this.ws?.close()
      throw e
    }
    this.node.port.onmessage = ({ data }) => {
      if (this.ws.readyState !== WebSocket.OPEN) return
      this.ws.send(data)
      const rms = Math.sqrt(data.reduce((s, x) => s + x * x, 0) / data.length)
      // Decibels: speech lies between about -50 and -10.
      this.level(Math.min(1, Math.max(0, (20 * Math.log10(rms + 1e-6) + 50) / 40)))
    }
    this.ctx.createMediaStreamSource(this.stream).connect(this.node)
  }

  connect() {
    const q = new URLSearchParams({ lang: this.lang, save: true, native: !!this.native })
    this.ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/live?${q}`)
    return new Promise((ok, fail) => {
      this.ws.onopen = ok
      this.ws.onmessage = ({ data }) => {
        const e = JSON.parse(data)
        if (e.type === 'level') return this.level(e.level)
        if (e.type === 'done' || e.type === 'error') { this.ended = true; this.release() }
        this.event(e)
      }
      this.ws.onclose = () => {
        fail(new Error('connection closed'))
        this.release()
        if (!this.ended) { this.ended = true; this.lost() }
      }
    })
  }

  /** Ends the recording; the last words and "done" still arrive. */
  stop() {
    this.release()
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send('finish')
  }

  release() {
    if (this.node) this.node.port.onmessage = null
    this.stream?.getTracks().forEach(t => t.stop())
    if (this.ctx && this.ctx.state !== 'closed') this.ctx.close()
  }
}
