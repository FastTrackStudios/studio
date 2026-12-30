// Diagnostic signals from fixtures.sh. Playwright intercepts only the
// fixture origin. No Drive API, credentials or songs are involved.
const [play,position,index,level,lossless,length] = await dioxus.recv();
const generation = window.reviewGeneration = (window.reviewGeneration ?? 0) + 1;
function stop() {
  const old = window.reviewTone;
  window.reviewTime = null;
  window.reviewTone = null;
  if (!old) return;
  const now = old.context.currentTime;
  old.gain.gain.cancelAndHoldAtTime(now);
  old.gain.gain.linearRampToValueAtTime(0,now+0.015);
  old.source.stop(now+0.015);
}
if (!play) { stop(); return; }
// Freeze timer updates until the replacement is decoded.
window.reviewTime = null;
const context = window.reviewAudio ??= new AudioContext();
await context.resume();
const url = index + (lossless ? ".wav" : ".mp3");
const bytes = await fetch(url,{cache:'no-store',headers:{Range:'bytes=0-'}});
if(!bytes.ok) { if(window.reviewGeneration === generation) stop(); return; }
const buffer = await context.decodeAudioData(await bytes.arrayBuffer());
if(window.reviewGeneration !== generation) return;
const source = context.createBufferSource(), gain = context.createGain();
source.buffer = buffer;
source.loop = true;
const now = context.currentTime;
gain.gain.setValueAtTime(0, now);
gain.gain.linearRampToValueAtTime(0.15*level, now+0.015);
source.connect(gain).connect(context.destination);
stop();
source.start(now,position%buffer.duration);
// The loop covers the handoff to the next synthetic track.
// The host stops the last track when its duration is reached.
window.reviewTone = {context,source,gain,url};
window.reviewTime = () => position + context.currentTime - now;
