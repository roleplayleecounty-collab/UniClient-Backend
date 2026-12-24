//! Lets the Discord bot see and change who has the UniClient Admin cape, and
//! nothing else. It has its own key, `BOT_ADMIN_KEY`, instead of an API token:
//! the narrowest token that could do this could also change every player's items.
//! Without the key set, every route here answers 404.

use std::{env, sync::LazyLock};

use aide::{
	OperationIo,
	axum::{
		ApiRouter,
		routing::{get_with, put_with},
	},
	transform::TransformOperation,
};
use axum::{
	Json,
	extract::{FromRequestParts, Path, Query, State},
	http::{StatusCode, request::Parts},
	response::{IntoResponse, Response},
};
use entities::{linked_account, prelude::*, sea_orm_active_enums::LinkProvider, user};
use schemars::JsonSchema;
use sea_orm::{ColumnTrait, DbErr, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
	api::{
		ApiState, error_response,
		v0::{
			cosmetics::{
				grant::{GrantError, grant_cosmetics, revoke_cosmetics},
				manage::admin_cape,
			},
			players::{PlayerError, lookup::resolve_username},
		},
	},
	utils::hash::sha256_hex,
};

const KEY_HEADER: &str = "X-Bot-Key";
/// Shorter keys are treated as not set, so a placeholder never opens this up.
const MIN_KEY_LENGTH: usize = 32;

/// The hash of the configured key, if there is a usable one.
static KEY_HASH: LazyLock<Option<String>> =
	LazyLock::new(|| key_hash(env::var("BOT_ADMIN_KEY").ok().as_deref()));

fn key_hash(key: Option<&str>) -> Option<String> {
	key.map(str::trim)
		.filter(|key| key.len() >= MIN_KEY_LENGTH)
		.map(|key| sha256_hex(key.as_bytes()))
}

/// Compares hashes, so timing says nothing useful about the key.
fn accepts(expected: Option<&str>, given: Option<&str>) -> Result<(), StatusCode> {
	let expected = expected.ok_or(StatusCode::NOT_FOUND)?;
	match given {
		Some(given) if sha256_hex(given.as_bytes()) == expected => Ok(()),
		_ => Err(StatusCode::UNAUTHORIZED),
	}
}

/// Proof that the request came from the Discord bot.
#[derive(Debug, OperationIo)]
#[aide(input)]
struct Bot;

impl FromRequestParts<ApiState> for Bot {
	type Rejection = StatusCode;

	async fn from_request_parts(
		parts: &mut Parts,
		_state: &ApiState,
	) -> Result<Self, Self::Rejection> {
		let given = parts.headers.get(KEY_HEADER).and_then(|value| value.to_str().ok());
		accepts(KEY_HASH.as_deref(), given).map(|()| Self)
	}
}

#[derive(thiserror::Error, Debug, OperationIo)]
pub enum BotAdminError {
	#[error("Give either a Discord id or a player")]
	NoTarget,
	#[error("That Discord account isn't linked to a player")]
	NotLinked,
	#[error("No such player")]
	PlayerMissing,
	#[error("The admin cape does not exist yet")]
	CapeMissing,
	#[error("That admin is built into the server and would get the cape back")]
	BuiltIn,
	#[error("Unable to query database: {0}")]
	Database(#[from] DbErr),
	#[error("Unable to change the cape: {0}")]
	Grant(#[from] GrantError),
}

impl IntoResponse for BotAdminError {
	fn into_response(self) -> Response {
		error_response(
			match self {
				Self::NoTarget => StatusCode::BAD_REQUEST,
				Self::NotLinked => StatusCode::FAILED_DEPENDENCY,
				Self::PlayerMissing => StatusCode::NOT_FOUND,
				Self::CapeMissing => StatusCode::SERVICE_UNAVAILABLE,
				Self::BuiltIn => StatusCode::CONFLICT,
				Self::Database(_) | Self::Grant(_) => StatusCode::INTERNAL_SERVER_ERROR,
			},
			self,
		)
	}
}

#[derive(Debug, Serialize, JsonSchema)]
struct AdminStatus {
	/// Their Minecraft UUID.
	id: Uuid,
	username: Option<String>,
	/// Whether they own the UniClient Admin cape.
	admin: bool,
	/// Whether the server itself names them an admin, so they can't be removed here.
	built_in: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FindQuery {
	/// A Discord user id, resolved through their linked account.
	discord: Option<String>,
	/// A Minecraft username or UUID.
	player: Option<String>,
}

pub(super) fn router() -> ApiRouter<ApiState> {
	ApiRouter::new()
		.api_route("/bot/admins", get_with(self::list, self::list_doc))
		.api_route("/bot/admins/find", get_with(self::find, self::find_doc))
		.api_route(
			"/bot/admins/{player}",
			put_with(self::give, self::give_doc).delete_with(self::take, self::take_doc),
		)
}

fn list_doc(op: TransformOperation) -> TransformOperation {
	op.id("botListAdmins").summary("List admin cape owners").tag("bot")
}

fn find_doc(op: TransformOperation) -> TransformOperation {
	op.id("botFindAdmin")
		.summary("Check if a player has the admin cape")
		.tag("bot")
}

fn give_doc(op: TransformOperation) -> TransformOperation {
	op.id("botGiveAdmin").summary("Give a player the admin cape").tag("bot")
}

fn take_doc(op: TransformOperation) -> TransformOperation {
	op.id("botTakeAdmin").summary("Take a player's admin cape").tag("bot")
}

fn is_built_in(player: Uuid) -> bool {
	admin_cape::ADMINS.iter().any(|(_, uuid)| *uuid == player)
}

async fn status_of(
	state: &ApiState,
	id: Uuid,
	username: Option<String>,
) -> Result<AdminStatus, BotAdminError> {
	let admin = match admin_cape::find(&state.database).await? {
		Some(cape) => admin_cape::owners(&state.database, cape.id, Some(id)).await?.len() == 1,
		None => false,
	};
	Ok(AdminStatus { id, username, admin, built_in: is_built_in(id) })
}

async fn username_of(state: &ApiState, id: Uuid) -> Result<Option<String>, DbErr> {
	Ok(User::find()
		.filter(user::Column::MinecraftUuid.eq(id))
		.one(&state.database)
		.await?
		.and_then(|player| player.username))
}

#[tracing::instrument(level = "debug", skip_all)]
async fn list(
	State(state): State<ApiState>,
	_bot: Bot,
) -> Result<Json<Vec<AdminStatus>>, BotAdminError> {
	let cape = admin_cape::find(&state.database).await?.ok_or(BotAdminError::CapeMissing)?;
	let owners = admin_cape::owners(&state.database, cape.id, None).await?;
	Ok(Json(
		owners
			.into_iter()
			.map(|player| AdminStatus {
				id: player.minecraft_uuid,
				built_in: is_built_in(player.minecraft_uuid),
				username: player.username,
				admin: true,
			})
			.collect(),
	))
}

#[tracing::instrument(level = "debug", skip(state, _bot))]
async fn find(
	State(state): State<ApiState>,
	_bot: Bot,
	Query(query): Query<FindQuery>,
) -> Result<Json<AdminStatus>, BotAdminError> {
	let (id, username) = if let Some(discord) = query.discord {
		let player = LinkedAccount::find()
			.filter(linked_account::Column::Provider.eq(LinkProvider::Discord))
			.filter(linked_account::Column::ProviderUserId.eq(discord))
			.find_also_related(User)
			.one(&state.database)
			.await?
			.and_then(|(_, player)| player)
			.ok_or(BotAdminError::NotLinked)?;
		(player.minecraft_uuid, player.username)
	} else if let Some(player) = query.player {
		let player = player.trim();
		if let Ok(id) = Uuid::parse_str(player) {
			(id, username_of(&state, id).await?)
		} else {
			let found = resolve_username(&state, player).await.map_err(|error| match error {
				PlayerError::Database(error) => BotAdminError::Database(error),
				_ => BotAdminError::PlayerMissing,
			})?;
			(found.id, Some(found.username))
		}
	} else {
		return Err(BotAdminError::NoTarget);
	};
	Ok(Json(status_of(&state, id, username).await?))
}

#[tracing::instrument(level = "debug", skip(state, _bot))]
async fn give(
	State(state): State<ApiState>,
	_bot: Bot,
	Path(player): Path<Uuid>,
) -> Result<Json<AdminStatus>, BotAdminError> {
	let cape = admin_cape::find(&state.database).await?.ok_or(BotAdminError::CapeMissing)?;
	grant_cosmetics(&state, &[player], &[cape.id]).await?;
	tracing::info!(%player, "the Discord bot gave the admin cape");
	let username = username_of(&state, player).await?;
	Ok(Json(status_of(&state, player, username).await?))
}

#[tracing::instrument(level = "debug", skip(state, _bot))]
async fn take(
	State(state): State<ApiState>,
	_bot: Bot,
	Path(player): Path<Uuid>,
) -> Result<Json<AdminStatus>, BotAdminError> {
	if is_built_in(player) {
		return Err(BotAdminError::BuiltIn);
	}
	let cape = admin_cape::find(&state.database).await?.ok_or(BotAdminError::CapeMissing)?;
	revoke_cosmetics(&state, &[player], &[cape.id]).await?;
	tracing::info!(%player, "the Discord bot took the admin cape");
	let username = username_of(&state, player).await?;
	Ok(Json(status_of(&state, player, username).await?))
}

#[cfg(test)]
mod tests {
	use axum::http::StatusCode;

	use super::{accepts, key_hash};

	const KEY: &str = "0123456789abcdef0123456789abcdef";

	#[test]
	fn only_the_exact_key_is_accepted() {
		let hash = key_hash(Some(KEY));
		assert_eq!(accepts(hash.as_deref(), Some(KEY)), Ok(()));
		assert_eq!(accepts(hash.as_deref(), Some("wrong")), Err(StatusCode::UNAUTHORIZED));
		assert_eq!(accepts(hash.as_deref(), Some("")), Err(StatusCode::UNAUTHORIZED));
		assert_eq!(accepts(hash.as_deref(), None), Err(StatusCode::UNAUTHORIZED));
	}

	#[test]
	fn an_unset_or_short_key_turns_the_routes_off() {
		for key in [None, Some(""), Some("short")] {
			let hash = key_hash(key);
			assert_eq!(accepts(hash.as_deref(), key), Err(StatusCode::NOT_FOUND));
		}
	}
}
