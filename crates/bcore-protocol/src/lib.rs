#![forbid(unsafe_code)]
//! BCore protocol implementation for Minecraft Java Edition 26.2 (protocol 776).

pub mod blocks;
pub mod chat;
pub mod chunk;
pub mod chunk_26_3;
pub mod chunk_store;
pub mod command;
pub mod commands;
pub mod console;
pub mod control;
pub mod entity;
pub mod gameplay;
mod item_components;
pub mod join;
pub mod join_26_3;
pub mod login;
pub mod nbt;
pub mod packet;
pub mod protocol;
pub mod protocol_26_3;
pub mod protocol_stream;
pub mod scoreboard;
pub mod selector;
pub mod server;
pub mod shared;
pub mod status;
pub mod tick;
pub mod world;
pub mod world_state;
