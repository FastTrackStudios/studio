// Shared by the comps' runtime and by the generator (the same function bakes the no-JS state).
// Asset names: <App>-<version>-<os>-<arch>.<ext>; today only "Studio" exists (the combined build).
var FTS = {
  repo: 'FastTrackStudios/studio',
  apps: {
    fasttrackstudio: { name: 'FastTrackStudio', host: 'https://fasttrackstudio.app' },
    session: { name: 'Session', host: 'https://session.fasttrackstudio.app' },
    ignition: { name: 'Ignition', host: 'https://ignition.fasttrackstudio.app' },
    signal: { name: 'Signal', host: 'https://signal.fasttrackstudio.app' }
  },
  baked: {
    tag: 'studio-v26.11.7', version: '26.11.7', date: '2026-11-29',
    assets: [
      { name: 'Studio-26.11.7-macos-arm64.dmg', size: 207173403, url: 'https://github.com/FastTrackStudios/studio/releases/download/studio-v26.11.7/Studio-26.11.7-macos-arm64.dmg' },
      { name: 'Studio-26.11.7-linux-x86_64.AppImage', size: 197593592, url: 'https://github.com/FastTrackStudios/studio/releases/download/studio-v26.11.7/Studio-26.11.7-linux-x86_64.AppImage' },
      { name: 'SHA256SUMS', size: 377, url: 'https://github.com/FastTrackStudios/studio/releases/download/studio-v26.11.7/SHA256SUMS' }
    ]
  }
};
var ASSET_RE = /^(Studio|FastTrackStudio|Session|Ignition|Signal)-(\d+\.\d+\.\d+)-(macos|linux|windows)-(arm64|x86_64)\.(dmg|AppImage|msi)$/;
function ftsParse(a) {
  var m = ASSET_RE.exec(a.name);
  return m ? { app: m[1].toLowerCase() === 'studio' ? 'studio' : m[1].toLowerCase(), os: m[3], arch: m[4], size: a.size, url: a.url, name: a.name } : null;
}
// The one rule: the app's own installer, else the combined Studio build, else nothing.
function ftsPick(app, os, assets) {
  var list = assets.map(ftsParse).filter(Boolean);
  var own = list.filter(function (a) { return a.app === app && a.os === os; })[0];
  if (own) return { state: 'own', asset: own };
  var studio = list.filter(function (a) { return a.app === 'studio' && a.os === os; })[0];
  if (studio) return { state: 'bundled', asset: studio };
  return { state: 'soon' };
}
function ftsMB(n) { return Math.round(n / 1e6) + ' MB'; }
function ftsCell(app, os, assets) {
  var p = ftsPick(app, os, assets), label = os === 'macos' ? 'macOS' : 'Linux';
  if (p.state === 'soon') return '<span class="cell soon"><b>Not yet</b><span>' + label + '</span></span>';
  var sub = p.state === 'bundled' ? 'Studio build · ' + ftsMB(p.asset.size) : ftsMB(p.asset.size);
  var tip = p.state === 'bundled' ? ' title="Studio is the combined build: it includes ' + FTS.apps[app].name + '"' : '';
  return '<a class="cell ' + p.state + '" href="' + p.asset.url + '"' + tip + '><b>Download</b><span>' + sub + '</span></a>';
}
