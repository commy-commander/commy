const WATCH_SOUND_BATCH = 960;
const WATCH_SOUND_QUANTUM = 128;

class WatchSoundTap extends AudioWorkletProcessor {
  constructor() {
    super();
    this.batch = new Float32Array(WATCH_SOUND_BATCH);
    this.filled = 0;
    this.at = 0;
  }

  process(inputs, outputs) {
    const input = inputs[0] || [];
    const output = outputs[0] || [];
    for (let channel = 0; channel < output.length; channel++) {
      const from = input[channel] || input[0];
      if (from) output[channel].set(from);
    }
    const frames = input.length ? input[0].length : output.length ? output[0].length : WATCH_SOUND_QUANTUM;
    for (let i = 0; i < frames; i++) {
      let sum = 0;
      for (let channel = 0; channel < input.length; channel++) sum += input[channel][i];
      if (this.filled === 0) this.at = currentFrame + i;
      this.batch[this.filled++] = input.length ? sum / input.length : 0;
      if (this.filled === WATCH_SOUND_BATCH) {
        const full = this.batch;
        this.port.postMessage({ at: this.at, samples: full }, [full.buffer]);
        this.batch = new Float32Array(WATCH_SOUND_BATCH);
        this.filled = 0;
      }
    }
    return true;
  }
}

registerProcessor("watch-sound-tap", WatchSoundTap);
