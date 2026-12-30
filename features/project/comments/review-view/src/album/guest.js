// This page has no account token. Authorization for media is the scoped cookie.
let secret, base, ticks;
let revision, failedUrl, retry, posting = false;
let waiting = false, active = true, authorized = false, live = false, timer, player, ctx, target, pending;
// Static module so the guest page never needs script evaluation.
const messages = [];
let waitingReader;
function send(msg) {
    if (!active) return;
    const text = JSON.stringify(msg);
    if (waitingReader) {
        const resolve = waitingReader;
        waitingReader = null;
        resolve(text);
    } else messages.push(text);
}
export function receive() {
    return messages.length ? Promise.resolve(messages.shift()) : new Promise(resolve => {waitingReader = resolve;});
}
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
const reopen = "Open the link you were sent again.";
const incomplete = "This link is not right. Check that all of it was copied.";
const slow = "Too many tries. Wait a minute.";
const replaced = "This mix has been replaced.";
async function request(path, body, headers = {}) {
    const r = await fetch(base + path, {cache:"no-store", redirect:"error", referrerPolicy:"no-referrer",
        signal:AbortSignal.timeout(!path ? 30000 : 6000), headers,
        ...(body ? {method:"POST", headers:{"Content-Type":"application/json"},body:JSON.stringify(body)} : {})});
    if (r.status === 410) {
        const reason = await r.json().catch(()=>({}));
        close(reason.error === "expired" ? "This link has expired." : "This link has ended");
        return null;
    }
    if (path === "/session" && [401,403,404,429].includes(r.status)) {
        waiting = true;
        const status = r.status === 429 ? slow : r.status !== 401 ? incomplete :
            body.password === undefined ? "Password required" : "That is not the password.";
        send({status});
        return null;
    }
    if (r.status === 401 || (!path && [403,404].includes(r.status))) {
        close(r.status === 404 ? incomplete : reopen);
        return null;
    }
    return r;
}
async function post(note) {
    if (posting) return;
    posting = true;
    try {
        const r = await request("/notes",note);
        if (!r) return;
        if (r.status === 201) {
            send({posted:true});
            refresh();
        } else {
            const full = r.status === 429 && (await r.json().catch(()=>({}))).error === "full";
            send({rejected:full ? "This link has reached its comment limit." : r.status === 404 ? replaced : r.status === 403 ? "Comments are off." :
                r.status === 429 ? slow : "Could not post comment."});
        }
    } catch {
        send({rejected:"Could not post comment. Check your connection."});
    } finally { posting = false; }
}
async function refresh(password) {
    if (!active || pending) return;
    clearTimeout(timer);
    pending = true; waiting = false;
    try {
        if (!authorized && secret) {
            if (password !== undefined) send({status:"Checking password…"});
            const session = await request("/session", {secret,password});
            if (!session) return;
            if (!session.ok) throw Error();
            secret = "";
        }
        authorized = true;
        const r = await request("",null,revision ? {"If-None-Match":revision} : {});
        if (!r) return;
        if (r.status === 304 && revision) {
            if (!live) send({notice:""});
            live = true;
            if (target && (retry || player?.audio.paused && target.play)) send({resume:true});
            return;
        }
        if (!r.ok) throw Error();
        const data = await r.json();
        revision = r.headers.get("etag");
        if (!Array.isArray(data.songs) || !data.songs.length) return close("No mixes available");
        if (!live) send({notice:""});
        live = true;
        send(data);
    } catch {
        live = false;
        // A slow manifest does not interrupt a healthy stream. Only media errors or revocation stop it.
        send(authorized && target ? {notice:"Connection lost · Retrying"} : {status:"Connection lost · Retrying"});
    } finally {
        pending = false;
        if (active && !waiting) timer = setTimeout(refresh,2000);
    }
}
function play(cmd) {
    if (!active) return;
    target = cmd;
    if (!cmd.play || !cmd.online) {
        player?.audio.pause();
        if (!cmd.online || cmd.seek || (player && player.key !== cmd.song + "/" + cmd.version)) flush();
        return;
    }
    if (![cmd.song,cmd.version].every(x => /^[\w-]{1,128}$/.test(x))) return close("Invalid link");
    const url = base + "/audio/" + cmd.song + "/" + cmd.version + (cmd.lossless ? "?quality=lossless" : "");
    if (failedUrl === url) {
        send({paused:true,notice:"This mix is not available. Ask for a new one."});
        return;
    }
    retry = false;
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
        audio.onerror = async () => {
            if (player?.audio !== audio) return;
            flush();
            try {
                const check = await request(url.slice(base.length),null,{Range:"bytes=0-0"});
                if (!check) return;
                check.body?.cancel();
                if (player || !active) return;
                if ([403,404,409].includes(check.status)) {
                    failedUrl = url;
                    retry = false;
                    send({paused:true,notice:check.status === 404 ? replaced : "This mix is not available. Ask for a new one."});
                    return;
                }
            } catch { /* The next heartbeat retries a transport failure. */ }
            if (!player) {
                retry = true;
                send({notice:"Playback interrupted · Retrying"});
            }
        };
    } else if (cmd.seek) player.audio.currentTime = cmd.seconds;
    player.volume.gain.setTargetAtTime(cmd.gain,ctx.currentTime,0.01);
    const audio = player.audio;
    if (audio.paused) audio.play().then(()=>send({notice:""})).catch(e=>{
        if (player?.audio===audio && e.name==="NotAllowedError") send({paused:true});
    });
}
export function start() {
secret = location.hash.slice(1);
history.replaceState(null, "", location.pathname);
const route = /^\/review\/([\w-]{1,128})\/([\w-]{1,128})\/?$/.exec(location.pathname);
base = route && "/studio/api/reviews/" + route[1] + "/" + route[2] + "/guest";
ticks = setInterval(() => {
    if (player && !player.audio.paused) send({time:player.audio.currentTime});
}, 150);
addEventListener("pagehide", () => close("Reopen the link to listen"), {once:true});

    if (!base) return close(incomplete);
    refresh();
}
export function command(text) {
    if (!active) return;
    const cmd = JSON.parse(text);
    if (cmd.close) return close("");
    if ("password" in cmd) refresh(cmd.password);
    if (cmd.manual) failedUrl = null;
    if ("play" in cmd) {
        try { play(cmd); }
        catch {
            retry = false;
            flush();
            send({paused:true,notice:"Could not start audio. Press play to try again."});
        }
    }
    if (cmd.post) post(cmd.post);
}
