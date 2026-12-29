// This browser as one device among a person's others (`studio-web-assembly`,
// `elsewhere`): one tab of it at a time, what it's called, and when it's
// looked at again.

/** This tab is the one that's a device from now on. A device has one key and
 * is in one place, so the tab before stops: `lost` is called there. */
export function takeOver(lost, browse = false) {
  return new Promise((mine) => {
    if (!navigator.locks) {
      mine(!browse);
      return;
    }
    navigator.locks
      .request('fts-other-computers', browse ? { ifAvailable: true } : { steal: true }, (lock) => {
        mine(!!lock);
        if (!lock) return;
        return new Promise(() => {});
      })
      .catch(() => { mine(false); lost(); });
  });
}

/** What the other computers call it. */
export function name() {
  const agent = navigator.userAgent;
  const is = (words) => words.some((word) => agent.includes(word));
  const tablet = agent.includes('Macintosh') && navigator.maxTouchPoints > 1;
  const on = is(['iPhone']) ? 'iPhone'
    : tablet || is(['iPad']) ? 'iPad'
      : is(['Android']) ? 'Android'
        : is(['Mac OS']) ? 'Mac'
          : is(['Windows']) ? 'Windows'
            : 'Linux';
  const browser = is(['Edg/']) ? 'Edge'
    : is(['Firefox', 'FxiOS']) ? 'Firefox'
      : is(['Chrome', 'CriOS']) ? 'Chrome'
        : 'Safari';
  return `${browser} on ${on}`;
}

/** `back` whenever the page is seen again, or the network is there again. */
export function whenBack(back) {
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') back();
  });
  window.addEventListener('pageshow', back);
  window.addEventListener('online', back);
}
