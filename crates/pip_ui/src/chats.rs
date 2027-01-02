use std::collections::HashMap;

use agent::{Conversation, Summary, ThreadId, Threads};
use gpui::{
    App, AppContext, BorrowAppContext, Context, Entity, EntityId, Global, SharedString, Task,
    WeakEntity,
};
use rustc_hash::FxHashMap;
use vault::Vault;
use workspace::{OpenVault, OpenVaultEvent};

use crate::{Chat, sentence};

/// The conversations of an open vault. Two windows that show one conversation share it.
pub struct Chats {
    vault: Vault,
    threads: Threads,
    list: Vec<Summary>,
    listing: Task<()>,
    open: FxHashMap<ThreadId, WeakEntity<Chat>>,
    problem: Option<SharedString>,
}

#[derive(Default)]
struct AllChats(HashMap<EntityId, Entity<Chats>>);

impl Global for AllChats {}

impl Chats {
    /// Whoever asks first makes it.
    pub fn of(open: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = open.entity_id();
        if let Some(chats) = cx.default_global::<AllChats>().0.get(&id) {
            return chats.clone();
        }
        let vault = open.read(cx).vault().clone();
        let chats = cx.new(|cx| {
            cx.on_release(|this: &mut Self, cx| {
                for chat in this.open.values().filter_map(WeakEntity::upgrade) {
                    chat.read(cx).stop();
                }
            })
            .detach();
            cx.subscribe(open, |this: &mut Self, _, event: &OpenVaultEvent, cx| {
                for chat in this.open.values().filter_map(WeakEntity::upgrade) {
                    chat.update(cx, |chat, cx| chat.follow_places(event, cx));
                }
            })
            .detach();
            let mut this = Self {
                threads: Threads::new(vault.clone()),
                vault,
                list: Vec::new(),
                listing: Task::ready(()),
                open: FxHashMap::default(),
                problem: None,
            };
            this.refresh(cx);
            this
        });
        cx.default_global::<AllChats>().0.insert(id, chats.clone());
        cx.observe_release(open, move |_, cx| {
            cx.update_default_global(|chats: &mut AllChats, _| chats.0.remove(&id));
        })
        .detach();
        chats
    }

    /// The last one first.
    pub fn list(&self) -> &[Summary] {
        &self.list
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let threads = self.threads.clone();
        let list = cx.background_spawn(async move { threads.list() });
        self.listing = cx.spawn(async move |this, cx| {
            let list = list.await;
            this.update(cx, |this, cx| {
                match list {
                    Ok(list) => (this.list, this.problem) = (list, None),
                    Err(error) => this.problem = Some(sentence(&error)),
                }
                cx.notify();
            })
            .ok();
        });
    }

    pub fn begin(&mut self, cx: &mut Context<Self>) -> Option<Entity<Chat>> {
        self.open_chat(Conversation::default(), cx)
    }

    /// Reads the file only when no window has the conversation. Blocks for one small file.
    pub fn open(&mut self, id: ThreadId, cx: &mut Context<Self>) -> Option<Entity<Chat>> {
        if let Some(chat) = self.open.get(&id).and_then(WeakEntity::upgrade) {
            return Some(chat);
        }
        match self.threads.read(id) {
            Ok(conversation) => self.open_chat(conversation?, cx),
            Err(error) => {
                self.problem = Some(sentence(&error));
                cx.notify();
                None
            }
        }
    }

    fn open_chat(
        &mut self,
        conversation: Conversation,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Chat>> {
        let id = conversation.id();
        let this = cx.weak_entity();
        let chat = Chat::open(
            self.vault.clone(),
            conversation,
            self.threads.clone(),
            this,
            cx,
        );
        match chat {
            Ok(chat) => {
                self.open.retain(|_, chat| chat.is_upgradable());
                self.open.insert(id, chat.downgrade());
                Some(chat)
            }
            Err(error) => {
                self.problem = Some(sentence(&error));
                cx.notify();
                None
            }
        }
    }

    /// Stops what runs there. The file does not come back.
    pub fn delete(&mut self, id: ThreadId, cx: &mut Context<Self>) {
        if let Some(chat) = self.open.remove(&id).and_then(|chat| chat.upgrade()) {
            chat.update(cx, |chat, _| chat.stop());
        }
        self.list.retain(|summary| summary.id != id);
        cx.notify();
        let threads = self.threads.clone();
        let deleted = cx.background_spawn(async move { threads.delete(id) });
        cx.spawn(async move |this, cx| {
            let deleted = deleted.await;
            this.update(cx, |this, cx| {
                if let Err(error) = deleted {
                    this.problem = Some(sentence(&error));
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }
}
