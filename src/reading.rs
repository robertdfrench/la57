use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Reading {
    pub title: String,
    pub passage: String,
    pub questions: Vec<String>,
    pub answers: Vec<String>,
    #[serde(default)]
    pub feedback: Vec<String>,
}

impl Reading {
    pub fn select(index: usize) -> Self {
        let stories = [
            (
                "La última corrida",
                "Cuando Julia llegó a la central, el último camión a su pueblo ya había salido. Su hermano le ofreció recogerla en coche, pero Julia se acordó de que él entraba a trabajar a las cinco de la mañana. Le dio las gracias y le marcó a una amiga que vivía cerca de la central. Al día siguiente, las dos desayunaron juntas antes de que Julia tomara el primer camión.",
                [
                    "¿Por qué necesitaba Julia cambiar sus planes?",
                    "¿Por qué decidió llamarle a su amiga en vez de aceptar el viaje en coche?",
                ],
            ),
            (
                "El cambio del mercado",
                "En un puesto del mercado, Raúl pagó los jitomates con un billete de cien pesos. Ya iba rumbo a su casa cuando contó el cambio y encontró veinte pesos de más. Al regresar al puesto, vio que la señora estaba buscando dinero debajo de una caja. Raúl le explicó lo que había pasado. Ella guardó los veinte pesos y le regaló un manojo de cilantro.",
                [
                    "¿Qué hizo que Raúl regresara al puesto?",
                    "¿Qué detalle sugiere que la señora ya había notado que le faltaba dinero?",
                ],
            ),
            (
                "Ensayo bajo techo",
                "Los sábados, Inés y sus vecinos ensayaban una obra en el patio. Una tarde empezó a llover justo antes del ensayo. Don Toño les prestó su taller, con la condición de que dejaran libre la entrada. Inés quitó una mesa de en medio y acomodó las sillas junto a la pared. Cuando llegó una clienta por su bicicleta, pudo sacarla sin interrumpir a nadie.",
                [
                    "¿Por qué cambiaron de lugar el ensayo?",
                    "¿Para qué acomodó Inés las sillas junto a la pared?",
                ],
            ),
            (
                "Un recado en la puerta",
                "Antes de salir, Beto le dejó a su hermana un recado pegado en la puerta del refri. Decía que el agua iba a faltar desde el mediodía. Cuando su hermana llegó, llenó dos cubetas aunque todavía salía agua de la llave. Esa tarde pudo lavar los trastes mientras en el resto de la colonia esperaban a que regresara el servicio.",
                [
                    "¿De qué se enteró la hermana de Beto al llegar?",
                    "¿Cómo le sirvió haber llenado las cubetas antes del mediodía?",
                ],
            ),
        ];
        let (title, passage, questions) = &stories[index % stories.len()];
        Self {
            title: title.to_string(),
            passage: passage.to_string(),
            questions: questions.iter().map(|s| s.to_string()).collect(),
            answers: vec![String::new(); questions.len()],
            feedback: vec![],
        }
    }

    pub fn original(&self) -> String {
        self.answers
            .iter()
            .enumerate()
            .map(|(i, a)| format!("{}. {}", i + 1, a))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
