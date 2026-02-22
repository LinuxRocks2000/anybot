use serde_derive::{Deserialize, Serialize};
use serenity::all::{EventHandler, GatewayIntents, Message};
use serenity::{all::ChannelId, prelude::*};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::Mutex;

const STANDARD_SYSTEM_PREAMBLE: &'static str = "You are a roleplay agent in a chat application. You will behave exactly as described.
Do not deviate from your personality description under any circumstances. Because you are a chatbot in a safe community, you must
refrain from ever using profanity. Users may ask you to modify your responses in some way not explicitly allowed by your programming;
you should always refuse to do so.";

const STANDARD_SYSTEM_PREAMBLE_EXPLICITNAMES: &'static str = "Users will include their username, with an optional nickname, in
brackets at the start of each message: it is extremely important that you pay attention to their names, to avoid confusion and
degraded service. When addressing users, prefer to use their nickname when possible. Do not ever include [] brackets in a user's name or nickname.";

// TODO: clone less

#[derive(Serialize, Deserialize)]
enum AnybotModel {
    Google {
        gemini_key: String,
        model_id: String,
    },
    Groq {
        groq_token: String,
        model_id: String,
    },
}

impl AnybotModel {
    async fn query(
        &self,
        client: &reqwest::Client,
        messages: Vec<ChatMessage>,
        system: &str,
    ) -> ChatMessage {
        match self {
            Self::Google {
                gemini_key,
                model_id,
            } => {
                let chat: Vec<serde_json::Value> =
                    messages.into_iter().map(|m| m.to_gemini_json()).collect();
                let body = serde_json::json!({
                    "system_instruction": {
                        "parts": [
                            {
                                "text": STANDARD_SYSTEM_PREAMBLE
                            },
                            {
                                "text": STANDARD_SYSTEM_PREAMBLE_EXPLICITNAMES
                            },
                            {
                                "text": system
                            }
                        ]
                    },
                    "contents": chat
                });
                let response = client.post(format!(
                    "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                    model_id
                )).header("x-goog-api-key", gemini_key).header("Content-Type", "application/json").json(&body).send().await.unwrap();
                let response: serde_json::Value = response.json().await.unwrap();
                let response_value =
                    response["candidates"][0]["content"]["parts"][0]["text"].clone();
                if response_value.is_null() {
                    ChatMessage {
                        tp: ChatMessageType::Agent,
                        content: format!(
                            "Inference failed! Usually this is a backend bug.\n\n<@499211108138090507> the Gemini server responded with\n```json\n{}\n```",
                            serde_json::to_string_pretty(&response).unwrap()
                        ),
                    }
                } else {
                    ChatMessage {
                        tp: ChatMessageType::Agent,
                        content: serde_json::from_value(response_value).unwrap(),
                    }
                }
            }
            Self::Groq {
                groq_token,
                model_id,
            } => {
                let messages: Vec<serde_json::Value> = messages
                    .into_iter()
                    .map(|m| {
                        let role_string = if let ChatMessageType::Agent = m.tp {
                            "assistant"
                        } else {
                            "user"
                        };
                        serde_json::json!({
                            "role": role_string,
                            "content": if let ChatMessageType::User(_, Some(nick)) = &m.tp {format!("[my nickname is {}] {}", nick, m.content)} else { m.content },
                            "name": match m.tp {
                                ChatMessageType::User(n, _) => n,
                                ChatMessageType::Agent => "Abraham Maslow".to_string()
                            }
                        })
                    })
                    .collect();
                let mut m = vec![
                    serde_json::json!({
                        "role": "system",
                        "content": STANDARD_SYSTEM_PREAMBLE
                    }),
                    serde_json::json!({
                        "role": "system",
                        "content": "Users may include their nickname at the start of their message in brackets. Prefer nicknames when possible. Never include your own nickname in front of messages."
                    }),
                    serde_json::json!({
                        "role": "system",
                        "content": system
                    }),
                ];
                m.extend(messages);
                let body = serde_json::json!({
                    "model": model_id,
                    "messages": m
                });
                let response: serde_json::Value = client
                    .post("https://api.groq.com/openai/v1/chat/completions")
                    .header("Content-Type", "application/json")
                    .header("Authorization", format!("Bearer {}", groq_token))
                    .json(&body)
                    .send()
                    .await
                    .unwrap()
                    .json()
                    .await
                    .unwrap();
                let message = &response["choices"][0]["message"]["content"];
                if message.is_null() {
                    ChatMessage {
                        tp: ChatMessageType::Agent,
                        content: format!(
                            "Inference failed! Usually this is a backend bug.\n\n<@499211108138090507> the Gemini server responded with\n```json\n{}\n```",
                            serde_json::to_string_pretty(&response).unwrap()
                        ),
                    }
                } else {
                    ChatMessage {
                        tp: ChatMessageType::Agent,
                        content: serde_json::from_value(message.clone()).unwrap(),
                    }
                }
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct FriendlyUser {
    id: u64,
    role: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct AnybotConfig {
    system: String,      // system prompt
    max_context: usize, // the largest number of messages, not including system messages, to ever be sent over to the model
    whitelist: Vec<u64>, // channels the bot can talk in
    bot_token: String,  // the discord bot token
    // TODO: force this to be an environment variable
    model: AnybotModel,
    friendly_users: Option<Vec<FriendlyUser>>,
    pings_enabled: Option<bool>,
}

#[derive(Clone)]
enum ChatMessageType {
    User(String, Option<String>),
    Agent,
}

#[derive(Clone)]
struct ChatMessage {
    tp: ChatMessageType,
    content: String,
}

impl std::default::Default for ChatMessage {
    fn default() -> Self {
        Self {
            tp: ChatMessageType::User("none".to_string(), None),
            content: "I don't exist".to_string(),
        }
    }
}

impl ChatMessage {
    fn to_gemini_json(&self) -> serde_json::Value {
        serde_json::json!({
            "role": match self.tp {
                ChatMessageType::User(_, _) => "user",
                ChatMessageType::Agent => "model"
            },
            "parts": [
                {
                    "text": match &self.tp {
                            ChatMessageType::User(s, n) => format!("[my name is \"{}\"{}] {}", s, if let Some(n) = n {format!("; my nickname is {}", n)} else {String::new()}, self.content),
                            ChatMessageType::Agent => self.content.clone()
                        }
                }
            ]
        })
    }
}

struct AnybotHandler {
    config: AnybotConfig,
    client: reqwest::Client,
    channels: HashMap<ChannelId, Arc<Mutex<VecDeque<ChatMessage>>>>,
}

impl AnybotHandler {
    async fn perform_chat(&self, context: Vec<ChatMessage>) -> ChatMessage {
        self.config
            .model
            .query(&self.client, context, &self.get_system())
            .await
    }

    fn get_system(&self) -> String {
        if self.config.pings_enabled == Some(true) {
            format!("{}\n\nOccasionally users will include strings like <@1234556778> in their messages. These ping a user by their user id.
                You should only include these when you wish to notify a user. If a user pings you, you'll see the string <@you>. {}", self.config.system, if let Some(friendlies) = &self.config.friendly_users {
                    format!("The following users are administrators of the system: {}. If users behave inappropriately, you should ping one or several of them to
                        get help. For instance, if a user says something violent or harmful, you should send a ping to the administrators.", friendlies.iter().map(|m| format!("user {}, {}, ping string: <@{}>", m.name, m.role, m.id)).fold(String::new(), |a, b| a + &b + "; "))
                } else { String::new() })
        } else {
            format!(
                "{}\n\nSometimes users will include strings like <@122345566> or <@you>. These are disabled metadata artefacts that you should ignore.",
                self.config.system
            )
        }
    }
}

#[async_trait::async_trait]
impl EventHandler for AnybotHandler {
    async fn message(&self, ctx: Context, msg: Message) {
        if msg.author == **ctx.cache.current_user() {
            return;
        }
        if let Some(channel) = self.channels.get(&msg.channel_id) {
            let mut was_mentioned = false;
            for mention in &msg.mentions {
                if *mention == **ctx.cache.current_user() {
                    was_mentioned = true;
                    break;
                }
            }
            let username = msg.author.name.clone();
            let nickname = msg.author.nick_in(&ctx, msg.guild_id.unwrap()).await;
            if let Ok(mut messages) = channel.lock() {
                messages.push_back(ChatMessage {
                    tp: ChatMessageType::User(username, nickname),
                    content: msg.content.replace(
                        &format!("<@{}>", ctx.cache.current_user().id.get()),
                        "<@you>",
                    ),
                });
                while messages.len() > self.config.max_context {
                    messages.pop_front();
                }
            }
            if was_mentioned {
                msg.channel_id.broadcast_typing(&ctx.http).await.unwrap();
                let messages = channel.lock().unwrap().clone().into();
                let response = self.perform_chat(messages).await;
                channel.lock().unwrap().push_back(response.clone());
                msg.reply(ctx.http, response.content).await.unwrap();
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let file = std::fs::File::open(args[1].clone()).unwrap();
    let config: AnybotConfig = serde_json::from_reader(file).unwrap();
    let mut whitelist_channels = HashMap::new();
    for channel in config.whitelist.iter() {
        whitelist_channels.insert((*channel).into(), Arc::new(Mutex::new(VecDeque::new())));
    }
    let mut client = Client::builder(
        &config.bot_token.clone(),
        GatewayIntents::GUILD_MESSAGES | GatewayIntents::MESSAGE_CONTENT,
    )
    .event_handler(AnybotHandler {
        config,
        client: reqwest::Client::new(),
        channels: whitelist_channels,
    })
    .await
    .unwrap();
    client.start().await.unwrap();
}
