/* Hands on what the microphone hears, 2048 numbers at a time. It has a file of
   its own: it runs beside the page. */
class Ear extends AudioWorkletProcessor {
  constructor() {
    super();
    this.all = new Float32Array(2048);
    this.n = 0;
  }
  process(inputs) {
    const one = inputs[0]?.[0];
    if (!one) return true;
    if (this.n + one.length > this.all.length) {
      this.port.postMessage(this.all.slice(0, this.n));
      this.n = 0;
    }
    this.all.set(one, this.n);
    this.n += one.length;
    return true;
  }
}
registerProcessor("ear", Ear);
