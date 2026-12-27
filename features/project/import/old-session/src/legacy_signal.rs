//! Old Signal stored a length-prefixed plug-in state. Each port carries a
//! snapshot of the entire rig, sometimes from a different edit. Use only
//! that instance's port. The host strips already have the sends and levels.
use serde::Deserialize;
use signal::Chain;

#[derive(Deserialize)]
struct State {
    fields: Fields,
}
#[derive(Deserialize)]
struct Fields {
    #[serde(rename = "signal-state")]
    signal: String,
}
#[derive(Deserialize)]
struct Rig {
    instance: Instance,
    preset: Chain,
}
#[derive(Deserialize)]
struct Instance {
    mode: String,
    port: Option<String>,
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Chain> {
    let (length, data) = bytes.split_at_checked(8)?;
    if u64::from_le_bytes(length.try_into().ok()?) != data.len() as u64 {
        return None;
    }
    let state: State = serde_json::from_slice(data).ok()?;
    let text: String = serde_json::from_str(&state.fields.signal).ok()?;
    let Rig { instance, mut preset } = serde_json::from_str(&text).ok()?;
    match instance.mode.as_str() {
        "multi-channel" => Some(preset),
        "port" => {
            let port = instance.port?;
            let layer = preset.lanes.iter_mut().find(|l| l.port.as_ref() == Some(&port))?;
            let mut chain = Chain::serial(port.clone(), std::mem::take(&mut layer.blocks));
            chain.lanes[0].name = port;
            chain.lanes[0].trigger = layer.trigger.take();
            chain.bypass = preset.bypass;
            Some(chain)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_instances_port_runs_and_the_host_keeps_the_level() {
        let rig = serde_json::json!({"instance":{"mode":"port","port":"Kit/In"},"preset":{"name":"Kit","lanes":[{"name":"other","blocks":[]},{"name":"In","port":"Kit/In","gain_db":-12.0,"blocks":[{"id":"comp","kind":{"signal":"comp"},"params":{"ratio":4.0},"bypass":false}]}]}});
        let state = serde_json::json!({"fields":{"signal-state":serde_json::to_string(&rig.to_string()).unwrap()}}).to_string();
        let mut bytes = (state.len() as u64).to_le_bytes().to_vec();
        bytes.extend(state.as_bytes());
        let chain = decode(&bytes).unwrap();
        assert_eq!(chain.lanes.len(), 1);
        assert_eq!(chain.lanes[0].gain_db, 0.);
        assert_eq!(chain.lanes[0].blocks[0].params["ratio"], 4.);
        bytes.pop();
        assert!(decode(&bytes).is_none());
    }
}
