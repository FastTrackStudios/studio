//! A kit in somebody's hands, whatever it is drawn as: what is chosen, what
//! is being turned, and where every edit goes.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use dioxus::prelude::*;
use face::hardware::Hold;
use sound_layers::{Action, Instrument, LayerId, Part, PartId, Source};

use crate::{
    KitHost, Played,
    controls::Hands,
    drums,
    edit::{self, CHOSEN},
    sounds::Shelf,
};

/// Whether the sounds are open, and what they're for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Browsing {
    No,
    /// A click adds a layer to this drum.
    New(PartId),
    /// A click changes this layer's sound.
    For(PartId, LayerId),
}

/// A kit in somebody's hands: what each screen of it is drawn from and works
/// with, a window's or a phone's.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    /// The kit as the song has it, or why it can't be read.
    pub saved: Memo<Result<Instrument, String>>,
    /// The kit as a hand has it now.
    pub shown: Memo<Instrument>,
    /// The drum that is shown, and its layer: the chosen ones, while the kit
    /// has them.
    pub part: Memo<Option<Part>>,
    pub layer: Memo<Option<LayerId>>,
    pub hands: Hands,
    /// A drag began (true) or ended: what it did is one step to undo.
    pub hold: Callback<bool>,
    /// The whole kit, in the song at once.
    pub keep: Callback<Instrument>,
    /// Why the last thing asked for wasn't done.
    pub trouble: Signal<Option<String>>,
    pub browsing: Signal<Browsing>,
    pub find: Signal<String>,
    pub every: Signal<bool>,
}

impl Held {
    /// Show the sounds there are for the layer that is shown.
    pub(crate) fn browse(self) {
        let mut browsing = self.browsing;
        if let Some(part) = self.part.peek().as_ref() {
            let layer = *self.layer.peek();
            browsing.set(layer.map_or(Browsing::New(part.id), |layer| Browsing::For(part.id, layer)));
        }
    }
}

/// The kit in `block`, saved as `state`; an edit gives `save` the text to
/// keep instead. The [`Hands`] and the [`Shelf`] are contexts from here on.
pub(crate) fn use_kit(block: String, state: Option<String>, save: EventHandler<String>) -> Held {
    let block = use_memo(use_reactive!(|block| block));
    let saved = use_memo(use_reactive!(|state| edit::read(state.as_deref())));
    // The text the song has, from the moment it is given to it.
    let kept = use_hook(|| Rc::new(RefCell::new((state.clone(), state.clone().unwrap_or_default()))));
    {
        let (told, text) = &mut *kept.borrow_mut();
        if *told != state {
            told.clone_from(&state);
            *text = state.clone().unwrap_or_default();
        }
    }
    // The kit as a hand has it now, while it holds something.
    let mut draft = use_signal(|| None::<Instrument>);
    let shown = use_memo(move || {
        let held = draft.read().clone();
        held.unwrap_or_else(|| saved.read().clone().unwrap_or_default())
    });
    let mut holding = use_signal(|| false);
    let mut trouble = use_signal(|| None::<String>);
    let host = use_hook(try_consume_context::<KitHost>);

    let keys = host.clone();
    let done = use_callback(move |()| {
        if let Some(KitHost(host)) = &keys
            && !keyboard_focus::typing()
        {
            host.give_keys_back();
        }
    });

    // Every edit ends here: the whole kit, one step to undo.
    let keeping = Rc::clone(&kept);
    let keep = use_callback(move |next: Instrument| {
        trouble.set(None);
        draft.set(None);
        let text = edit::write(&next);
        keeping.borrow_mut().1.clone_from(&text);
        save.call(text);
        done.call(());
    });
    let edit = use_callback(move |actions: Vec<Action>| match edit::all(&shown.peek(), &actions) {
        Ok(next) => keep.call(next),
        Err(why) => trouble.set(Some(format!("That can't be done: {why}."))),
    });
    let (hearing, heard) = (host.clone(), Rc::clone(&kept));
    let turn = use_callback(move |action: Action| {
        let Ok(next) = shown.peek().apply(&action) else { return };
        if !*holding.peek() {
            keep.call(next);
        } else if next != *shown.peek() {
            if let Some(KitHost(host)) = &hearing {
                let state = heard.borrow().1.clone();
                let block = block.peek();
                host.hear(
                    Played {
                        block: &block,
                        state: &state,
                    },
                    &action,
                );
            }
            draft.set(Some(next));
        }
    });
    let hold = use_callback(move |holds: bool| {
        holding.set(holds);
        if holds {
            return;
        }
        // Taken before it is kept, which writes here too.
        let held = draft.write().take();
        if let Some(next) = held {
            keep.call(next);
        }
    });
    use_context_provider(|| Hold(hold));

    let striking = host.clone();
    let strike = use_callback(move |(part, velocity): (PartId, u8)| {
        let key = shown.peek().part(part).and_then(edit::key_of);
        if let (Some(KitHost(host)), Some(key)) = (&striking, key) {
            let state = kept.borrow().1.clone();
            let block = block.peek();
            host.strike(
                Played {
                    block: &block,
                    state: &state,
                },
                key,
                velocity,
            );
        }
    });
    let hands = use_context_provider(|| Hands {
        drag: Signal::new(None),
        dial: Signal::new(None),
        part: Signal::new(None),
        layer: Signal::new(None),
        edit,
        turn,
        strike,
        struck: Signal::new(None),
    });
    let part = use_memo(move || {
        let kit = shown.read();
        let chosen = (*hands.part.read()).and_then(|part| kit.part(part));
        chosen.or(kit.parts.first()).cloned()
    });
    let layer = use_memo(move || part.read().as_ref().and_then(|part| shown_layer(part, *hands.layer.read())));

    let mut browsing = use_signal(|| Browsing::No);
    let mut was_open = use_signal(|| false);
    use_effect(move || {
        let open = *browsing.read() != Browsing::No;
        if *was_open.peek() != open {
            was_open.set(open);
            done.call(());
        }
    });
    // The sounds follow the drum and the layer that are chosen.
    use_effect(move || {
        let chosen = part.read().as_ref().map(|part| part.id);
        let layer = *layer.read();
        let follows = match (*browsing.peek(), chosen) {
            (Browsing::No, _) | (_, None) => Browsing::No,
            (Browsing::New(on), Some(part)) if on == part => Browsing::New(on),
            (_, Some(part)) => layer.map_or(Browsing::New(part), |layer| Browsing::For(part, layer)),
        };
        if *browsing.peek() != follows {
            browsing.set(follows);
        }
    });
    let find = use_signal(String::new);
    let every = use_signal(|| false);
    let shelf = use_shelf(host, shown, hands, browsing, find, every, trouble);
    use_context_provider(|| shelf);
    Held {
        saved,
        shown,
        part,
        layer,
        hands,
        hold,
        keep,
        trouble,
        browsing,
        find,
        every,
    }
}

/// The layer shown of `part`: the chosen one, else its last.
fn shown_layer(part: &Part, chosen: Option<LayerId>) -> Option<LayerId> {
    let there = chosen.filter(|chosen| part.layers.iter().any(|layer| layer.id == *chosen));
    there.or_else(|| part.layers.last().map(|layer| layer.id))
}

/// The sounds there are, looked for once when they're first wanted, and what
/// choosing one does.
fn use_shelf(
    host: Option<KitHost>,
    shown: Memo<Instrument>,
    hands: Hands,
    browsing: Signal<Browsing>,
    find: Signal<String>,
    every: Signal<bool>,
    mut trouble: Signal<Option<String>>,
) -> Shelf {
    let mut sounds = use_signal(|| None);
    let mut known = use_signal(BTreeMap::new);
    let mut browsing = browsing;
    let mut looked = use_signal(|| false);
    let looking = host.clone();
    let look = use_callback(move |()| {
        if std::mem::replace(&mut *looked.write(), true) {
            return;
        }
        let Some(KitHost(host)) = looking.clone() else {
            sounds.set(Some(Rc::new(Vec::new())));
            return;
        };
        spawn(async move {
            match host.sounds().await {
                Ok(found) => sounds.set(Some(Rc::new(found))),
                Err(why) => {
                    trouble.set(Some(why));
                    // The next one who wants them asks again.
                    looked.set(false);
                }
            }
        });
    });
    use_effect(move || {
        if *browsing.read() != Browsing::No {
            look.call(());
        }
    });
    let learning = host.clone();
    let learn = use_callback(move |pack: String| {
        let Some(KitHost(host)) = learning.clone() else { return };
        if known.peek().contains_key(&pack) {
            return;
        }
        spawn(async move {
            // One that can't be read says so when it's chosen.
            if let Ok(found) = host.articulations(pack.clone()).await {
                known.write().insert(pack, Rc::new(found));
            }
        });
    });
    // Which choice was the last: a slow drive may answer an older one later.
    let mut asked = use_signal(|| 0_u32);
    let choose = use_callback(move |(part, on, pack): (PartId, Option<LayerId>, String)| {
        let Some(KitHost(host)) = host.clone() else { return };
        *asked.write() += 1;
        let turn = *asked.peek();
        spawn(async move {
            let there = known.peek().get(&pack).cloned();
            let articulations = match there {
                Some(there) => there,
                None => match host.articulations(pack.clone()).await {
                    Ok(found) => {
                        let found = Rc::new(found);
                        known.write().insert(pack.clone(), Rc::clone(&found));
                        found
                    }
                    Err(why) => {
                        trouble.set(Some(why));
                        return;
                    }
                },
            };
            if turn != *asked.peek() {
                return;
            }
            let kit = shown.peek().clone();
            let Some(whose) = kit.part(part) else { return };
            let source = Source::in_part(whose, &pack, &articulations);
            let (action, layer) = edit::put(&kit, part, on, source);
            hands.edit.call(vec![action]);
            let mut chosen = hands.layer;
            chosen.set(Some(layer));
            if matches!(*browsing.peek(), Browsing::New(_)) {
                browsing.set(Browsing::For(part, layer));
            }
            hands.strike.call((part, CHOSEN));
        });
    });
    // The arrows work with the list closed too: it's looked for then.
    let mut waiting = use_signal(|| None::<(PartId, LayerId, bool)>);
    let step_now = use_callback(move |(part, layer, back): (PartId, LayerId, bool)| {
        let kit = shown.peek().clone();
        let (Some(whose), Some((_, now))) = (kit.part(part), kit.layer(layer)) else {
            return;
        };
        let Some(all) = sounds.peek().clone() else { return };
        let kinds = drums::kinds_of(whose);
        let only = (!*every.peek() && !kinds.is_empty()).then_some(kinds);
        let listed = edit::listed(&all, only, &find.peek());
        if let Some(next) = edit::beside(&listed, &now.source.pack, back) {
            choose.call((part, Some(layer), next.pack.clone()));
        }
    });
    let step = use_callback(move |asked| {
        if sounds.peek().is_some() {
            step_now.call(asked);
        } else {
            waiting.set(Some(asked));
            look.call(());
        }
    });
    use_effect(move || {
        if sounds.read().is_none() {
            return;
        }
        let asked = waiting.write().take();
        if let Some(asked) = asked {
            step_now.call(asked);
        }
    });
    Shelf {
        sounds,
        known,
        learn,
        choose,
        step,
    }
}
