// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice chat's sound. Battle.net leaves it to Vivox, a service of Unity,
//! whose own library is the only thing that speaks to it. That library is
//! not free software and is no part of openbnet: it is fetched from Unity
//! once the user agreed to it ([`library`]), and loaded by a small program
//! of its own, `openbnet-voice`, that the launcher starts for a call and
//! talks to in lines of JSON ([`wire`], [`helper`]).

pub mod helper;
pub mod library;
pub mod token;
pub mod wire;
