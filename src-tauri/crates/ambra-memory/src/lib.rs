use ambra_ai::AiClient;
use ambra_core::dto::{PersonaDimension, PersonaMemoryDto};
use ambra_core::AmbraError;
use ambra_db::DbHandle;

pub struct MemoryEngine<C: AiClient> {
    pub _db: DbHandle,
    pub _ai: C,
}

impl<C: AiClient> MemoryEngine<C> {
    pub fn new(db: DbHandle, ai: C) -> Self {
        Self { _db: db, _ai: ai }
    }

    pub fn normalize_for_tombstone(text: &str) -> String {
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    }

    pub fn supported_dimensions() -> [PersonaDimension; 5] {
        [
            PersonaDimension::ProfileRelations,
            PersonaDimension::LifeEpisodes,
            PersonaDimension::PrinciplesLessons,
            PersonaDimension::IdeasQuestions,
            PersonaDimension::PsychologyPatterns,
        ]
    }

    pub fn placeholder_list(&self) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
        Ok(Vec::new())
    }

    pub async fn placeholder_list_async(&self) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
        tokio::task::yield_now().await;
        self.placeholder_list()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;

    #[test]
    fn memory_engine_exposes_five_canonical_dimensions() {
        assert_eq!(
            MemoryEngine::<MockAiClient>::supported_dimensions().len(),
            5
        );
        assert_eq!(
            MemoryEngine::<MockAiClient>::normalize_for_tombstone("  Hello   World "),
            "hello world"
        );
    }
}
