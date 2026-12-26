//! The messages between games and servers. `network.js` of a project has the other side of them.
//!
//! To add one, add a variant here and handle it in `server.rs` and `network.js`. Raise
//! [`crate::PROTOCOL_VERSION`] if older games would misunderstand it.

use crate::math::{Quat, Vec3};
use crate::{ObjectId, PlayerId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The variables of an object, by name.
pub type Vars = Map<String, Value>;

/// Who moves an object and sets its variables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Authority {
    #[default]
    Server,
    Owner,
}

/// Whose code a game wants to call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RpcTarget {
    #[default]
    Server,
    All,
    Others,
    Owner,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub id: PlayerId,
    pub name: String,
    /// Whatever the game of the player sent along, such as the chosen character.
    #[serde(default)]
    pub data: Value,
}

/// An object as it is when a game first hears about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnData {
    pub id: ObjectId,
    /// Path of the prefab below `public/`, for objects that are not in the scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
    /// Its id in the scene file, for those that are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    pub owner: PlayerId,
    pub authority: Authority,
    pub position: Vec3,
    pub rotation: Quat,
    /// Relative to its parent.
    pub scale: Vec3,
    pub vars: Vars,
    /// Whether it was created just now, and not only heard of now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_new: bool,
    /// For a character whose player can predict it: which code and map the server moves it with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted: Option<String>,
}

/// What a game sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ClientMessage {
    Hello {
        version: u32,
        name: String,
        #[serde(default)]
        data: Value,
    },
    Rpc {
        id: ObjectId,
        name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        to: RpcTarget,
    },
    Vars {
        id: ObjectId,
        vars: Vars,
    },
    Input {
        id: ObjectId,
        seq: u32,
        #[serde(default)]
        data: Value,
    },
    Ping {
        time: f64,
    },
    /// The game has the scene, and wants to hear what is in it now. Until then it hears of nothing there, and
    /// nothing else that it sends counts.
    Entered {
        /// As the server gave it with the scene.
        turn: u32,
    },
}

/// What a server sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ServerMessage {
    Welcome {
        version: u32,
        player: PlayerId,
        tick_rate: u32,
        send_rate: u32,
        /// How exactly positions are sent, in metres.
        precision: f32,
        /// What to load before [`ClientMessage::Entered`].
        scene: String,
        /// How often the server changed the scene before.
        turn: u32,
        time: f64,
        players: Vec<PlayerInfo>,
        /// The packages that have code on the server. Only that code sets their variables.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        packages: Vec<String>,
    },
    /// The game cannot join, or has to leave. The connection closes after it.
    Reject {
        reason: String,
    },
    /// Everyone goes to another scene, or to the same one from its start. All objects of the old one are gone, and
    /// what follows is about the new one. The players stay.
    Scene {
        /// What to load before [`ClientMessage::Entered`].
        scene: String,
        /// As in the welcome.
        turn: u32,
        /// The clock of the server begins anew with each scene.
        time: f64,
    },
    /// Everything that was there when the game entered the scene has been sent.
    Ready {
        /// If the game only hears of what is near its player: the ids of the objects of the scene that are not
        /// in the game anymore. All others that it does not hear of are far away.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gone: Option<Vec<String>>,
    },
    Join {
        player: PlayerInfo,
    },
    Leave {
        player: PlayerId,
    },
    Spawn {
        object: SpawnData,
    },
    /// It is not in the game anymore.
    Despawn {
        id: ObjectId,
        /// Its id in the scene file, for one of the scene. A game that it is far away from only knows that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scene: Option<String>,
    },
    /// It is still there, but so far away that the game does not hear of it until it comes near again.
    Far {
        id: ObjectId,
    },
    Owner {
        id: ObjectId,
        owner: PlayerId,
    },
    /// The server moves an object that the game of its owner moves otherwise. That game answers with
    /// a transform that has the teleport flag.
    Teleport {
        id: ObjectId,
        position: Vec3,
        rotation: Quat,
    },
    /// Variables of an object that changed.
    Vars {
        id: ObjectId,
        /// Those that are sent as a whole.
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        vars: Vars,
        /// What changed inside of the others, as edits: see [`crate::changes`]. They are for the value that the server
        /// sent before, so a game needs all of these messages since it heard of the object.
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        changes: Vars,
        /// How many of these there were about the object, with this one. Not sent: the server leaves out those that
        /// a player does not need with it.
        #[serde(skip)]
        number: u64,
    },
    Rpc {
        id: ObjectId,
        name: String,
        args: Value,
        from: PlayerId,
    },
    Pong {
        time: f64,
        server: f64,
    },
}
