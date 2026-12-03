//! MongoDB access: the Rust counterpart of `VisitorRepository`, `VisitorTemplate` and `MongoConfig`.

use std::time::Duration;

use futures_util::TryStreamExt;
use mongodb::bson::{Bson, DateTime, doc, oid::ObjectId};
use mongodb::{Client, Collection};
use serde::{Deserialize, Serialize};

/// Same database the Java app used: `MongoConfig.getDatabaseName()` hardcodes it, so it wins over
/// the database named in the connection string (that one only acts as the auth database).
const DATABASE: &str = "CoderPraBhuApi";
const COLLECTION: &str = "visitor";

/// One document in the `visitor` collection, in the shape Spring Data wrote it.
/// `zonedDateTime` is a BSON date (UTC instant), as `ZonedDateTimeWriteConverter` stored it.
#[derive(Debug, Serialize, Deserialize)]
pub struct VisitorDoc {
    #[serde(rename = "_id")]
    pub id: ObjectId,
    pub ip: String,
    pub device: String,
    #[serde(rename = "zonedDateTime")]
    pub zoned_date_time: DateTime,
}

#[derive(Clone)]
pub struct Store {
    visitors: Collection<VisitorDoc>,
}

impl Store {
    pub async fn connect(uri: &str) -> mongodb::error::Result<Self> {
        // Parsing a mongodb+srv:// URI does a DNS lookup, so retry a DNS blip at startup
        // (3 attempts, 5s then 10s apart), like MongoConfig.resolveConnectionStringWithRetry.
        let mut attempt = 1;
        let client = loop {
            match Client::with_uri_str(uri).await {
                Ok(client) => break client,
                Err(e) if attempt < 3 => {
                    tracing::warn!("MongoDB connection string failed (attempt {attempt}): {e}");
                    tokio::time::sleep(Duration::from_secs(5 * attempt)).await;
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        };
        Ok(Self {
            visitors: client.database(DATABASE).collection(COLLECTION),
        })
    }

    pub async fn insert(&self, visitor: &VisitorDoc) -> mongodb::error::Result<()> {
        self.visitors.insert_one(visitor).await?;
        Ok(())
    }

    pub async fn count(&self) -> mongodb::error::Result<u64> {
        self.visitors.count_documents(doc! {}).await
    }

    /// Number of distinct IPs: `$group` by `ip`, then `$count`, as in `VisitorTemplate`.
    pub async fn unique_ips(&self) -> mongodb::error::Result<i64> {
        let pipeline = [
            doc! { "$group": { "_id": "$ip" } },
            doc! { "$count": "count" },
        ];
        let mut cursor = self.visitors.aggregate(pipeline).await?;
        let count = match cursor.try_next().await? {
            Some(result) => match result.get("count") {
                Some(Bson::Int32(n)) => i64::from(*n),
                Some(Bson::Int64(n)) => *n,
                _ => 0,
            },
            // $count emits no document at all for an empty collection.
            None => 0,
        };
        Ok(count)
    }
}
