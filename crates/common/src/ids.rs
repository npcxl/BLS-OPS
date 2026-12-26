//! Typed identifiers shared across workspaces, servers, sessions and tasks.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Creates a fresh random identifier.
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            /// Wraps an existing UUID, for example one loaded from storage.
            pub fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            /// Returns the underlying UUID.
            pub fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Ok(Self(Uuid::parse_str(value)?))
            }
        }

        impl From<Uuid> for $name {
            fn from(value: Uuid) -> Self {
                Self(value)
            }
        }

        impl From<$name> for Uuid {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

id_type!(
    /// Identifies an isolated workspace.
    WorkspaceId
);
id_type!(
    /// Identifies a configured server entry.
    ServerId
);
id_type!(
    /// Identifies a live SSH or local session.
    SessionId
);
id_type!(
    /// Identifies a background task.
    TaskId
);
id_type!(
    /// Identifies a step inside a task or plan.
    StepId
);
id_type!(
    /// Identifies a single tool invocation.
    ToolCallId
);
id_type!(
    /// Identifies an approval request.
    ApprovalId
);
id_type!(
    /// Identifies a chat message.
    MessageId
);
id_type!(
    /// Identifies an AI provider configuration.
    ProviderId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_round_trip_through_text() {
        let first = TaskId::new();
        let second = TaskId::new();
        assert_ne!(first, second);

        let text = first.to_string();
        let parsed: TaskId = text.parse().expect("displayed id must parse");
        assert_eq!(parsed, first);
    }

    #[test]
    fn ids_serialize_transparently() {
        let id = ServerId::new();
        let json = serde_json::to_string(&id).expect("serialize id");
        assert_eq!(json, format!("\"{id}\""));
        let decoded: ServerId = serde_json::from_str(&json).expect("deserialize id");
        assert_eq!(decoded, id);
    }
}
