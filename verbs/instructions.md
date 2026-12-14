For the verb you are given, create a JSON object containing its conjugations in
present indicative, preterite, imperfect, future, condicional, present
subjunctive, imperfect subjunctive, as well as the gerund and past participle.
Use Mexican Spanish for the conjugations and provide five natural example
sentences in Mexican Spanish for each array. Return this object as your final
JSON response. It must comply with verbs/schema.json. If the verb you are given
is not a valid verb in Mexican Spanish, stop immediately and return an error.

Set the top-level `english` array to one or more concise American English
translations of the infinitive. Include its common meanings in Mexican
Spanish and use natural English equivalents, including any relevant register.
A short English gloss can cue production of the Spanish infinitive. Use a
precise first gloss, distinguish separate senses, and retain grammatical roles.

Each example must contain four strings. The field `full` is the complete sentence and
`blanked` is the same sentence with exactly one occurrence of the target verb
form replaced by four underscores (`____`). Keep every other character the
same, including punctuation and accents. For gerund and participle examples,
blank the gerund or participle and leave any auxiliary verb visible. In the
other arrays, blank the form corresponding to that array's mood and tense.

Set the example's `english` field to a natural, complete American English
translation of `full`. Preserve the meaning, subject, and register. Use the
subject label to resolve any implicit subject in Spanish. Leave all the words
visible in the English sentence, including the translation of the blanked verb.

Set `subject` to the pronoun for the subject of the blanked verb, even when
that pronoun is implicit. For gerunds and participles, use the subject of the
clause containing the blank. Use exactly one of `yo`, `tú`, `él`, `ella`,
`Ud`, `nosotros`, `Uds.`, `ellos`, or `ellas`. Choose sentences with a
subject that can be represented by one of these labels.

Here is an example:

```json
{
  "infinitive": "comer",
  "english": ["to eat", "to have lunch"],
  "conjugations": {
    "gerund": "comiendo",
    "participle": "comido",
    "indicative": {
      "present": {
        "yo": "como",
        "tú": "comes",
        "él": "come",
        "nosotros": "comemos",
        "Uds.": "comen"
      },
      "preterite": {
        "yo": "comí",
        "tú": "comiste",
        "él": "comió",
        "nosotros": "comimos",
        "Uds.": "comieron"
      },
      "imperfect": {
        "yo": "comía",
        "tú": "comías",
        "él": "comía",
        "nosotros": "comíamos",
        "Uds.": "comían"
      },
      "future": {
        "yo": "comeré",
        "tú": "comerás",
        "él": "comerá",
        "nosotros": "comeremos",
        "Uds.": "comerán"
      },
      "conditional": {
        "yo": "comería",
        "tú": "comerías",
        "él": "comería",
        "nosotros": "comeríamos",
        "Uds.": "comerían"
      }
    },
    "subjunctive": {
      "present": {
        "yo": "coma",
        "tú": "comas",
        "él": "coma",
        "nosotros": "comamos",
        "Uds.": "coman"
      },
      "imperfect": {
        "yo": "comiera",
        "tú": "comieras",
        "él": "comiera",
        "nosotros": "comiéramos",
        "Uds.": "comieran"
      }
    }
  },
  "examples": {
    "gerundo": [
      {
        "full": "Yo estoy comiendo con mis amigos",
        "blanked": "Yo estoy ____ con mis amigos",
        "subject": "yo",
        "english": "I'm eating with my friends."
      },
      {
        "full": "El perro está comiendo su cena",
        "blanked": "El perro está ____ su cena",
        "subject": "él",
        "english": "The dog is eating its dinner."
      },
      {
        "full": "Estamos comiendo tacos de suadero en el puesto de la esquina",
        "blanked": "Estamos ____ tacos de suadero en el puesto de la esquina",
        "subject": "nosotros",
        "english": "We're eating suadero tacos at the stand on the corner."
      },
      {
        "full": "Mi hermana está comiendo una quesadilla de flor de calabaza",
        "blanked": "Mi hermana está ____ una quesadilla de flor de calabaza",
        "subject": "ella",
        "english": "My sister is eating a squash blossom quesadilla."
      },
      {
        "full": "Los niños siguen comiendo elotes en la plaza",
        "blanked": "Los niños siguen ____ elotes en la plaza",
        "subject": "ellos",
        "english": "The kids are still eating corn on the cob in the plaza."
      }
    ],
    "participle": [
      {
        "full": "Nunca he comido chapulines",
        "blanked": "Nunca he ____ chapulines",
        "subject": "yo",
        "english": "I've never eaten grasshoppers."
      },
      {
        "full": "Espero que ya hayas comido",
        "blanked": "Espero que ya hayas ____",
        "subject": "tú",
        "english": "I hope you've already eaten."
      },
      {
        "full": "Ya hemos comido en esa fonda varias veces",
        "blanked": "Ya hemos ____ en esa fonda varias veces",
        "subject": "nosotros",
        "english": "We've eaten at that little restaurant several times."
      },
      {
        "full": "Cuando llegamos a la fiesta, los niños ya habían comido",
        "blanked": "Cuando llegamos a la fiesta, los niños ya habían ____",
        "subject": "ellos",
        "english": "By the time we got to the party, the kids had already eaten."
      },
      {
        "full": "¿Alguna vez has comido una torta ahogada?",
        "blanked": "¿Alguna vez has ____ una torta ahogada?",
        "subject": "tú",
        "english": "Have you ever had a torta ahogada, a sandwich drenched in sauce?"
      }
    ],
    "indicative": {
      "present": [
        {
          "full": "Yo como fruta todos los días",
          "blanked": "Yo ____ fruta todos los días",
          "subject": "yo",
          "english": "I eat fruit every day."
        },
        {
          "full": "Nosotros comemos juntos los domingos",
          "blanked": "Nosotros ____ juntos los domingos",
          "subject": "nosotros",
          "english": "We eat together on Sundays."
        },
        {
          "full": "¿Comes tus tacos con salsa verde?",
          "blanked": "¿____ tus tacos con salsa verde?",
          "subject": "tú",
          "english": "Do you put green salsa on your tacos?"
        },
        {
          "full": "Mi papá come chilaquiles los sábados",
          "blanked": "Mi papá ____ chilaquiles los sábados",
          "subject": "él",
          "english": "My dad eats chilaquiles on Saturdays."
        },
        {
          "full": "¿Ustedes comen en la fonda de la esquina?",
          "blanked": "¿Ustedes ____ en la fonda de la esquina?",
          "subject": "Uds.",
          "english": "Do you all eat at the little restaurant on the corner?"
        }
      ],
      "preterite": [
        {
          "full": "Ayer comí con mis amigos",
          "blanked": "Ayer ____ con mis amigos",
          "subject": "yo",
          "english": "I ate with my friends yesterday."
        },
        {
          "full": "Ellos comieron antes de salir",
          "blanked": "Ellos ____ antes de salir",
          "subject": "ellos",
          "english": "They ate before they left."
        },
        {
          "full": "¿Comiste pozole en la fiesta?",
          "blanked": "¿____ pozole en la fiesta?",
          "subject": "tú",
          "english": "Did you have pozole at the party?"
        },
        {
          "full": "Mi hermana comió una torta de milanesa",
          "blanked": "Mi hermana ____ una torta de milanesa",
          "subject": "ella",
          "english": "My sister had a breaded cutlet sandwich."
        },
        {
          "full": "El domingo comimos barbacoa en el mercado",
          "blanked": "El domingo ____ barbacoa en el mercado",
          "subject": "nosotros",
          "english": "On Sunday we had barbacoa at the market."
        }
      ],
      "imperfect": [
        {
          "full": "De niño, comía en casa de mis abuelos",
          "blanked": "De niño, ____ en casa de mis abuelos",
          "subject": "yo",
          "english": "When I was a kid, I used to eat at my grandparents' house."
        },
        {
          "full": "Antes comíamos juntos todos los días",
          "blanked": "Antes ____ juntos todos los días",
          "subject": "nosotros",
          "english": "We used to eat together every day."
        },
        {
          "full": "De chico, ¿comías tamales en las posadas?",
          "blanked": "De chico, ¿____ tamales en las posadas?",
          "subject": "tú",
          "english": "When you were a kid, did you eat tamales at the posadas?"
        },
        {
          "full": "Mi abuelo siempre comía frijoles de la olla con tortillas calientes",
          "blanked": "Mi abuelo siempre ____ frijoles de la olla con tortillas calientes",
          "subject": "él",
          "english": "My grandfather always ate pot beans with warm tortillas."
        },
        {
          "full": "Mis primos comían esquites al salir de la escuela",
          "blanked": "Mis primos ____ esquites al salir de la escuela",
          "subject": "ellos",
          "english": "My cousins used to eat Mexican street corn in a cup after school."
        }
      ],
      "future": [
        {
          "full": "Mañana comeré en casa",
          "blanked": "Mañana ____ en casa",
          "subject": "yo",
          "english": "I'll eat at home tomorrow."
        },
        {
          "full": "El domingo comeremos con la familia",
          "blanked": "El domingo ____ con la familia",
          "subject": "nosotros",
          "english": "We'll eat with the family on Sunday."
        },
        {
          "full": "¿Comerás con nosotros después del partido?",
          "blanked": "¿____ con nosotros después del partido?",
          "subject": "tú",
          "english": "Will you eat with us after the game?"
        },
        {
          "full": "Mi hermana comerá en la fonda durante su hora de comida",
          "blanked": "Mi hermana ____ en la fonda durante su hora de comida",
          "subject": "ella",
          "english": "My sister is going to eat at the little restaurant during her lunch break."
        },
        {
          "full": "Los invitados comerán mole después de la ceremonia",
          "blanked": "Los invitados ____ mole después de la ceremonia",
          "subject": "ellos",
          "english": "The guests will have mole after the ceremony."
        }
      ],
      "conditional": [
        {
          "full": "Yo comería más verduras si supiera prepararlas",
          "blanked": "Yo ____ más verduras si supiera prepararlas",
          "subject": "yo",
          "english": "I'd eat more vegetables if I knew how to prepare them."
        },
        {
          "full": "Nosotros comeríamos afuera si hiciera buen tiempo",
          "blanked": "Nosotros ____ afuera si hiciera buen tiempo",
          "subject": "nosotros",
          "english": "We'd eat outside if the weather were nice."
        },
        {
          "full": "¿Comerías tacos de lengua si te invitara?",
          "blanked": "¿____ tacos de lengua si te invitara?",
          "subject": "tú",
          "english": "Would you eat tongue tacos if I treated you?"
        },
        {
          "full": "Mi hermano comería pozole todos los días si pudiera",
          "blanked": "Mi hermano ____ pozole todos los días si pudiera",
          "subject": "él",
          "english": "My brother would eat pozole every day if he could."
        },
        {
          "full": "Mis primos comerían en el mercado si tuvieran tiempo",
          "blanked": "Mis primos ____ en el mercado si tuvieran tiempo",
          "subject": "ellos",
          "english": "My cousins would eat at the market if they had time."
        }
      ]
    },
    "subjunctive": {
      "present": [
        {
          "full": "Espero que comas bien durante el viaje",
          "blanked": "Espero que ____ bien durante el viaje",
          "subject": "tú",
          "english": "I hope you eat well during the trip."
        },
        {
          "full": "Es importante que comamos antes de salir",
          "blanked": "Es importante que ____ antes de salir",
          "subject": "nosotros",
          "english": "It's important that we eat before we leave."
        },
        {
          "full": "Mi mamá quiere que coma antes de irme",
          "blanked": "Mi mamá quiere que ____ antes de irme",
          "subject": "yo",
          "english": "My mom wants me to eat before I go."
        },
        {
          "full": "Mi tía prefiere que su hijo coma en casa",
          "blanked": "Mi tía prefiere que su hijo ____ en casa",
          "subject": "él",
          "english": "My aunt prefers that her son eat at home."
        },
        {
          "full": "Les traje unas tortas para que coman en el camino",
          "blanked": "Les traje unas tortas para que ____ en el camino",
          "subject": "Uds.",
          "english": "I brought you all some sandwiches to eat on the way."
        }
      ],
      "imperfect": [
        {
          "full": "Mi abuela quería que comiera un poco más",
          "blanked": "Mi abuela quería que ____ un poco más",
          "subject": "yo",
          "english": "My grandmother wanted me to eat a little more."
        },
        {
          "full": "Si comiéramos más temprano, tendríamos tiempo para pasear",
          "blanked": "Si ____ más temprano, tendríamos tiempo para pasear",
          "subject": "nosotros",
          "english": "If we ate earlier, we'd have time to go for a walk."
        },
        {
          "full": "Te traje una torta para que comieras algo antes del partido",
          "blanked": "Te traje una torta para que ____ algo antes del partido",
          "subject": "tú",
          "english": "I brought you a sandwich so you could eat something before the game."
        },
        {
          "full": "Mi tía quería que su hijo comiera antes de ir a la escuela",
          "blanked": "Mi tía quería que su hijo ____ antes de ir a la escuela",
          "subject": "él",
          "english": "My aunt wanted her son to eat before going to school."
        },
        {
          "full": "Les servimos el pozole temprano para que comieran antes de la posada",
          "blanked": "Les servimos el pozole temprano para que ____ antes de la posada",
          "subject": "Uds.",
          "english": "We served you all the pozole early so you could eat before the posada."
        }
      ]
    }
  }
}
```
