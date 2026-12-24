//! The UniClient Admin cape. The server makes it on startup if it is missing and
//! gives it to the players in [`ADMINS`] only. It is never listed in the store,
//! so nobody else can buy or equip it.

use axum::body::Bytes;
use chrono::Utc;
use entities::{
	cosmetic, cosmetic_allowed_slot, player_owned_cosmetic,
	prelude::*,
	sea_orm_active_enums::{BodySlot, CosmeticType},
	user,
};
use sea_orm::{
	ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait,
	QueryFilter, Set,
};
use uuid::Uuid;

use super::create::{store_cosmetic_file, store_cover};
use crate::{
	api::{ApiState, v0::cosmetics::grant::grant_cosmetics},
	database::DatabaseUserExt,
};

pub(in crate::api) const NAME: &str = "UniClient Admin";
const DESCRIPTION: &str = "Only for the UniClient team.";
const TEXTURE: &[u8] = include_bytes!("../../../../../assets/admin_cape/cape.png");
const COVER: &[u8] = include_bytes!("../../../../../assets/admin_cape/cover.png");

/// Who wears the cape, by Minecraft UUID (names change, UUIDs don't).
pub(in crate::api) const ADMINS: [(&str, Uuid); 2] = [
	("LunarWithUniClnt", Uuid::from_u128(0x63f01712_64dc_4327_b0aa_ea537164dd53)),
	("YkNorth", Uuid::from_u128(0xd11393b5_446c_4b0e_9a86_24707d613d5d)),
];

pub(in crate::api) fn spawn(state: ApiState) {
	tokio::spawn(async move {
		if let Err(error) = ensure(&state).await {
			tracing::warn!("Unable to set up the {NAME} cape: {error}");
		}
	});
}

/// The cape itself, once the server has made it.
pub(in crate::api) async fn find(
	db: &impl ConnectionTrait,
) -> Result<Option<cosmetic::Model>, DbErr> {
	Cosmetic::find()
		.filter(cosmetic::Column::Name.eq(NAME))
		.filter(cosmetic::Column::Type.eq(CosmeticType::Cape))
		.one(db)
		.await
}

/// Everyone who owns the cape, or just `only` if they do.
pub(in crate::api) async fn owners(
	db: &impl ConnectionTrait,
	cape_id: i32,
	only: Option<Uuid>,
) -> Result<Vec<user::Model>, DbErr> {
	let ids: Vec<i32> = PlayerOwnedCosmetic::find()
		.filter(player_owned_cosmetic::Column::CosmeticId.eq(cape_id))
		.all(db)
		.await?
		.into_iter()
		.map(|owned| owned.player_id)
		.collect();
	let mut players = User::find().filter(user::Column::Id.is_in(ids));
	if let Some(only) = only {
		players = players.filter(user::Column::MinecraftUuid.eq(only));
	}
	players.all(db).await
}

async fn ensure(state: &ApiState) -> Result<(), String> {
	let cape = match find(&state.database).await.map_err(|e| e.to_string())? {
		Some(cape) => cape,
		None => create(state).await?,
	};

	let mut missing = Vec::new();
	for (name, uuid) in ADMINS {
		let player = User::get_or_create(&state.database, uuid).await.map_err(|e| e.to_string())?;
		let owns = PlayerOwnedCosmetic::find()
			.filter(player_owned_cosmetic::Column::PlayerId.eq(player.id))
			.filter(player_owned_cosmetic::Column::CosmeticId.eq(cape.id))
			.count(&state.database)
			.await.map_err(|e| e.to_string())?
			> 0;
		if !owns {
			tracing::info!(player = name, "giving the {NAME} cape");
			missing.push(uuid);
		}
	}
	if !missing.is_empty() {
		grant_cosmetics(state, &missing, &[cape.id]).await.map_err(|e| e.to_string())?;
	}
	Ok(())
}

async fn create(state: &ApiState) -> Result<cosmetic::Model, String> {
	let stored = store_cosmetic_file(
		state,
		&CosmeticType::Cape,
		Bytes::from_static(TEXTURE),
		"png".to_string(),
		Some("image/png".to_string()),
		&[None],
	)
	.await.map_err(|e| e.to_string())?;
	let cover_asset_id = store_cover(state, COVER).await.map_err(|e| e.to_string())?;

	let now = Utc::now().fixed_offset();
	let cape = cosmetic::ActiveModel {
		r#type: Set(CosmeticType::Cape),
		asset_id: Set(Some(stored.asset.id)),
		cover_asset_id: Set(Some(cover_asset_id)),
		name: Set(Some(NAME.to_string())),
		description: Set(Some(DESCRIPTION.to_string())),
		// Unlisted: owners still see and wear it, the store never shows it.
		enabled: Set(false),
		created_at: Set(now),
		updated_at: Set(now),
		..Default::default()
	}
	.insert(&state.database)
	.await.map_err(|e| e.to_string())?;

	cosmetic_allowed_slot::Entity::insert(cosmetic_allowed_slot::ActiveModel {
		cosmetic_id: Set(cape.id),
		slot: Set(BodySlot::Cape),
	})
	.exec(&state.database)
	.await.map_err(|e| e.to_string())?;

	crate::api::v0::cosmetics::notify_catalog_updated(state);
	tracing::info!(id = cape.id, "created the {NAME} cape");
	Ok(cape)
}
