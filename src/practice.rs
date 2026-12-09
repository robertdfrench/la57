use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::deck::Card;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub pregunta: String,
    pub respuestas: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum Content {
    Espacio {
        consigna: String,
        respuestas: Vec<String>,
    },
    OpcionMultiple {
        consigna: String,
        opciones: Vec<String>,
        correcta: usize,
    },
    Lectura {
        consigna: String,
        texto: String,
        preguntas: Vec<Question>,
    },
    RespuestaLibre {
        consigna: String,
        ejemplo: String,
        criterios: Vec<String>,
    },
    Anotacion {
        consigna: String,
        texto: String,
        preguntas: Vec<Question>,
    },
    Referentes {
        consigna: String,
        texto: String,
        preguntas: Vec<Question>,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Generated {
    pub tema: String,
    #[serde(flatten)]
    pub content: Content,
}

impl Generated {
    pub fn validate(&self) -> Result<()> {
        fn field(text: &str, max: usize) -> bool {
            !text.trim().is_empty()
                && text.chars().count() <= max
                && !text.chars().any(|c| c.is_control() && c != '\n')
        }
        fn fields(items: &[String], min: usize, max: usize) -> bool {
            (min..=max).contains(&items.len())
                && items.iter().all(|item| field(item, 400))
                && items.iter().enumerate().all(|(i, item)| {
                    !items[..i]
                        .iter()
                        .any(|other| normalized(other) == normalized(item))
                })
        }
        let (_, prompt, passage) = self.presentation();
        ensure!(
            field(&self.tema, 100)
                && field(prompt, 600)
                && passage.is_none_or(|text| field(text, 2500)),
            "Texto de ejercicio inválido"
        );
        let valid = match &self.content {
            Content::Espacio {
                consigna,
                respuestas,
            } => consigna.matches("____").count() == 1 && fields(respuestas, 1, 8),
            Content::OpcionMultiple {
                opciones, correcta, ..
            } => fields(opciones, 2, 6) && (1..=opciones.len()).contains(correcta),
            Content::RespuestaLibre {
                ejemplo, criterios, ..
            } => field(ejemplo, 800) && fields(criterios, 1, 6),
            Content::Lectura { preguntas, .. }
            | Content::Anotacion { preguntas, .. }
            | Content::Referentes { preguntas, .. } => {
                (2..=6).contains(&preguntas.len())
                    && preguntas
                        .iter()
                        .all(|q| field(&q.pregunta, 300) && fields(&q.respuestas, 1, 8))
            }
        };
        ensure!(
            valid,
            "Respuestas o campos inválidos para el tipo de ejercicio"
        );
        Ok(())
    }

    pub fn presentation(&self) -> (&'static str, &str, Option<&str>) {
        match &self.content {
            Content::Espacio { consigna, .. } => ("Completa el espacio", consigna, None),
            Content::OpcionMultiple { consigna, .. } => ("Opción múltiple", consigna, None),
            Content::Lectura {
                consigna, texto, ..
            } => ("Comprensión lectora", consigna, Some(texto)),
            Content::RespuestaLibre { consigna, .. } => ("Respuesta libre", consigna, None),
            Content::Anotacion {
                consigna, texto, ..
            } => ("Anotación gramatical", consigna, Some(texto)),
            Content::Referentes {
                consigna, texto, ..
            } => ("Referentes de pronombres", consigna, Some(texto)),
        }
    }
}

pub enum Practice {
    Catalog(Card),
    Generated { id: String, item: Generated },
}

impl Practice {
    pub fn id(&self) -> &str {
        match self {
            Self::Catalog(card) => &card.id,
            Self::Generated { id, .. } => id,
        }
    }

    pub fn summary(&self) -> Value {
        match self {
            Self::Catalog(card) => card.summary(),
            Self::Generated { item, .. } => {
                let (kind, prompt, _) = item.presentation();
                json!({"id": self.id(), "tipo": kind, "tema": item.tema, "consigna": prompt})
            }
        }
    }

    pub fn content(&self) -> Option<&Content> {
        match self {
            Self::Catalog(_) => None,
            Self::Generated { item, .. } => Some(&item.content),
        }
    }

    pub fn questions(&self) -> &[Question] {
        match self.content() {
            Some(
                Content::Lectura { preguntas, .. }
                | Content::Anotacion { preguntas, .. }
                | Content::Referentes { preguntas, .. },
            ) => preguntas,
            _ => &[],
        }
    }

    pub fn expected(&self, index: usize) -> Option<Vec<&str>> {
        match self {
            Self::Catalog(card) => Some(vec![card.answer.as_str()]),
            Self::Generated { item, .. } => match &item.content {
                Content::Espacio { respuestas, .. } => {
                    Some(respuestas.iter().map(String::as_str).collect())
                }
                Content::OpcionMultiple {
                    opciones, correcta, ..
                } => Some(vec![opciones.get(correcta - 1)?.as_str()]),
                Content::RespuestaLibre { .. } => None,
                _ => Some(
                    self.questions()
                        .get(index)?
                        .respuestas
                        .iter()
                        .map(String::as_str)
                        .collect(),
                ),
            },
        }
    }
}

pub fn normalized(answer: &str) -> String {
    answer
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .nfc()
        .collect()
}
