// Hands the microphone's samples to the page in pieces of 100 ms.
registerProcessor('tap', class extends AudioWorkletProcessor {
  constructor() {
    super()
    this.buf = new Float32Array(1600)
    this.n = 0
  }
  process([channels]) {
    for (const x of channels[0] || []) {
      this.buf[this.n++] = x
      if (this.n === this.buf.length) {
        this.port.postMessage(this.buf)
        this.buf = new Float32Array(1600)
        this.n = 0
      }
    }
    return true
  }
})
