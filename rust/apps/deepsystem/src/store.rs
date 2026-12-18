//! In-memory conversation state for DeepSystem.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Error,
}

impl Role {
    pub fn api_name(self) -> Option<&'static str> {
        match self {
            Role::User => Some("user"),
            Role::Assistant => Some("assistant"),
            Role::Error => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct Conversation {
    pub id: u64,
    pub title: String,
    pub messages: Vec<Message>,
}

impl Conversation {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            title: "New Chat".to_owned(),
            messages: Vec::new(),
        }
    }

    pub fn push_message(&mut self, role: Role, content: impl Into<String>) {
        let text = content.into();
        if role == Role::User && self.messages.is_empty() {
            self.title = derive_title(&text);
        }
        self.messages.push(Message { role, content: text });
    }
}

pub fn derive_title(prompt: &str) -> String {
    let first_line = prompt.lines().find(|l| !l.trim().is_empty()).unwrap_or("New Chat").trim();
    let mut chars = first_line.chars();
    let head: String = chars.by_ref().take(32).collect();
    if chars.next().is_some() {
        format!("{}…", head.trim_end())
    } else {
        head
    }
}

#[derive(Debug)]
pub struct ChatStore {
    next_id: u64,
    pub conversations: Vec<Conversation>,
    pub active_id: u64,
}

impl Default for ChatStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatStore {
    pub fn new() -> Self {
        let first = Conversation::new(1);
        Self {
            next_id: 2,
            conversations: vec![first],
            active_id: 1,
        }
    }

    pub fn new_conversation(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.conversations.insert(0, Conversation::new(id));
        self.active_id = id;
        id
    }

    pub fn delete_conversation(&mut self, id: u64) {
        self.conversations.retain(|c| c.id != id);
        if self.conversations.is_empty() {
            let new_id = self.next_id;
            self.next_id += 1;
            self.conversations.push(Conversation::new(new_id));
            self.active_id = new_id;
        } else if self.active_id == id {
            self.active_id = self.conversations[0].id;
        }
    }

    pub fn active(&self) -> Option<&Conversation> {
        self.conversations.iter().find(|c| c.id == self.active_id)
    }

    pub fn active_mut(&mut self) -> Option<&mut Conversation> {
        let active_id = self.active_id;
        self.conversations.iter_mut().find(|c| c.id == active_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_clean_titles_and_manages_lifecycle() {
        assert_eq!(derive_title("  Hello world  "), "Hello world");
        assert!(derive_title("A very long prompt that should truncate neatly beyond thirty two chars").ends_with('…'));

        let mut store = ChatStore::new();
        let initial = store.active_id;
        store.active_mut().unwrap().push_message(Role::User, "Explain Wayland");
        assert_eq!(store.active().unwrap().title, "Explain Wayland");

        let second = store.new_conversation();
        assert_ne!(second, initial);
        store.delete_conversation(second);
        assert_eq!(store.active_id, initial);
        store.delete_conversation(initial);
        assert_eq!(store.conversations.len(), 1);
        assert_eq!(store.active().unwrap().title, "New Chat");
    }
}
