// This page has no account token. Authorization for media is the scoped cookie.
let secret = location.hash.slice(1);
history.replaceState(null, "", location.pathname);
const route = /^\/review\/([\w-]{1,128})\/([\w-]{1,128})\/?$/.exec(location.pathname);
const base = route && "/studio/api/reviews/" + route[1] + "/" + route[2] + "/guest";
let waiting = false, active = true, authorized = false, live = false, timer, player, ctx, target, pending;
const send = msg => { if (active) dioxus.send(msg); };
function flush() {
    if (!player) return;
    const {audio, volume} = player;
    player = null;
    audio.pause();
    audio.removeAttribute("src");
    audio.load();
    volume.disconnect();
}
function close(status) {
    send({status});
    active = false;
    secret = "";
    clearTimeout(timer);
    clearInterval(ticks);
    flush();
    ctx?.close();
}
const ticks = setInterval(() => {
    if (player && !player.audio.paused) send({time:player.audio.currentTime});
}, 150);
addEventListener("pagehide", () => close("Reopen the link to listen"), {once:true});
async function request(path, body) {
    const r = await fetch(base + path, {cache:"no-store", redirect:"error", referrerPolicy:"no-referrer",
        signal:AbortSignal.timeout(6000), ...(body ? {method:"POST", headers:{"Content-Type":"application/json"},body:JSON.stringify(body)} : {})});
    if (r.status === 401 && path === "/session") {
        waiting = true; send({status:"Password required"});
        return null;
    }
    if ([401,403,404,410].includes(r.status)) {
        close("This link has ended");
        return null;
    }
    if (!r.ok) throw Error();
    return r;
}
async function refresh(password) {
    if (!active || pending) return;
    clearTimeout(timer);
    pending = true; waiting = false;
    try {
        if (!authorized && secret) {
            if (password !== undefined) send({status:"Checking password…"});
            if (!await request("/session", {secret,password})) return;
            secret = "";
        }
        authorized = true;
        const r = await request("");
        if (!r) return;
        const data = await r.json();
        if (data.expires <= Date.now()) return close("This link has ended");
        if (!Array.isArray(data.songs) || !data.songs.length) return close("No mixes available");
        if (!live) send({notice:""});
        live = true;
        send(data);
    } catch {
        live = false;
        player?.audio.pause();
        send(authorized && target ? {notice:"Connection lost · Retrying"} : {status:"Connection lost · Retrying"});
    } finally {
        pending = false;
        if (active && !waiting) timer = setTimeout(refresh,2000);
    }
}
function play(cmd) {
    if (!active) return;
    target = cmd;
    if (!cmd.play || !live || !cmd.online) {
        player?.audio.pause();
        if (!cmd.online || cmd.seek || (player && player.key !== cmd.song + "/" + cmd.version)) flush();
        return;
    }
    if (![cmd.song,cmd.version].every(x => /^[\w-]{1,128}$/.test(x))) return close("Invalid link");
    const url = base + "/audio/" + cmd.song + "/" + cmd.version + (cmd.lossless ? "?quality=lossless" : "");
    ctx ??= new AudioContext();
    ctx.resume();
    if (url !== player?.url) {
        flush();
        const audio = new Audio(url);
        const volume = ctx.createGain();
        ctx.createMediaElementSource(audio).connect(volume).connect(ctx.destination);
        player = {audio,volume,url,key:cmd.song + "/" + cmd.version};
        audio.currentTime = cmd.seconds;
        audio.onended = () => {if (player?.audio === audio) {flush();send({ended:true});}};
        audio.onerror = () => {
            if (player?.audio !== audio) return;
            send({notice:"Playback interrupted · Retrying"});
            flush();
        };
    } else if (cmd.seek) player.audio.currentTime = cmd.seconds;
    player.volume.gain.setTargetAtTime(cmd.gain,ctx.currentTime,0.01);
    const audio = player.audio;
    if (audio.paused) audio.play().then(()=>send({notice:""})).catch(e=>{
        if (player?.audio===audio && e.name==="NotAllowedError") send({paused:true});
    });
}
if (!base) return close("Invalid link");
refresh();
while (active) {
    const cmd = await dioxus.recv();
    if (cmd.close) return close("");
    if ("password" in cmd) refresh(cmd.password);
    if ("play" in cmd) play(cmd);
    if (cmd.post) request("/notes",cmd.post).then(r=>{if(r) refresh();}).catch(()=>send({notice:"Could not post comment"}));
}
