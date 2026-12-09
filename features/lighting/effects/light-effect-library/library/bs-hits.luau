-- Better Strangers' name for `drum follow`, kept so its sessions still play it, with its
-- settings as the defaults. The effect is `_drum-follow.luau`.
return use("drum follow")({ alias = "drum follow", song = "Better Strangers", piece = 2, floor = 0.12, spread = 1, tint = 0.5, tags = { "drums", "snare", "follow" }, about = "follows the played snare (ctx.hits): each hit lifts one column (a different one each hit) from a floor and falls over a beat, tinted cyan, never white; the lowest lamps take every hit — a snare that follows the drummer" })
