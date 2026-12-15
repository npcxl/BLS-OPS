/** Short local tones. One context for the WebView, no audio files or network requests. */
export type Cue = "send" | "queue" | "attention" | "success" | "failed" | "stopped";
type Note = readonly [frequency: number, offset: number, duration: number, level: number];

const notes: Record<Cue, readonly Note[]> = {
  send: [[740, 0, .085, .5]],
  queue: [[494, 0, .09, .5]],
  attention: [[659, 0, .16, .84], [659, .185, .22, .72]],
  success: [[523, 0, .21, .82], [784, .115, .32, .75]],
  failed: [[440, 0, .20, .82], [330, .125, .28, .78]],
  stopped: [[392, 0, .16, .65]],
};

let context: AudioContext | undefined;
function getAudio(): AudioContext | undefined {
  if (typeof AudioContext === "undefined") return;
  try {
    if (!context || context.state === "closed") context = new AudioContext();
    return context;
  } catch {
    return;
  }
}

// WebView may require a user gesture to unlock sound before an asynchronous task finishes.
export function prepareOperationAudio() {
  const audio = getAudio();
  if (audio && audio.state !== "running") {
    try { void audio.resume().catch(() => {}); } catch { /* audio is optional */ }
  }
}

export function playCue(cue: Cue, volume: number): boolean {
  if (volume <= 0) return false;
  const audio = getAudio();
  if (!audio) return false;
  try {
    // Never enqueue old sounds while playback is blocked.
    if (audio.state !== "running") {
      prepareOperationAudio();
      return false;
    }
    const start = audio.currentTime + .005;
    for (const [hz, offset, duration, level] of notes[cue]) {
      const tone = audio.createOscillator();
      const envelope = audio.createGain();
      const at = start + offset;
      tone.type = "sine";
      tone.frequency.setValueAtTime(hz, at);
      envelope.gain.setValueAtTime(0, at);
      envelope.gain.linearRampToValueAtTime(.15 * level * Math.min(volume, 100) / 100, at + .009);
      envelope.gain.exponentialRampToValueAtTime(.0001, at + duration);
      envelope.gain.linearRampToValueAtTime(0, at + duration + .008);
      tone.connect(envelope);
      envelope.connect(audio.destination);
      tone.onended = () => { tone.disconnect(); envelope.disconnect(); };
      tone.start(at);
      tone.stop(at + duration + .01);
    }
    return true;
  } catch {
    return false;
  }
}
