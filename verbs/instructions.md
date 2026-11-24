For the verb you are given, create a JSON object containing its conjugations in
present indicative, preterite, imperfect, future, condicional, present
subjunctive, imperfect subjunctive, as well as the gerund and past participle.
Use Mexican Spanish for the conjugations and provide five natural example
sentences in Mexican Spanish for each array. Return this object as your final
JSON response. It must comply with verbs/schema.json. If the verb you are given
is not a valid verb in Mexican Spanish, stop immediately and return an error.

Each example must contain three strings. The field `full` is the complete sentence and
`blanked` is the same sentence with exactly one occurrence of the target verb
form replaced by four underscores (`____`). Keep every other character the
same, including punctuation and accents. For gerund and participle examples,
blank the gerund or participle and leave any auxiliary verb visible. In the
other arrays, blank the form corresponding to that array's mood and tense.

Set `subject` to the pronoun for the subject of the blanked verb, even when
that pronoun is implicit. For gerunds and participles, use the subject of the
clause containing the blank. Use exactly one of `yo`, `tú`, `él`, `ella`,
`Ud`, `nosotros`, `Uds.`, `ellos`, or `ellas`. Choose sentences with a
subject that can be represented by one of these labels.

Here is an example:

```json
{
	"infinitive": "comer",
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
				"subject": "yo"
			},
			{
				"full": "El perro está comiendo su cena",
				"blanked": "El perro está ____ su cena",
				"subject": "él"
			},
			{
				"full": "Estamos comiendo tacos de suadero en el puesto de la esquina",
				"blanked": "Estamos ____ tacos de suadero en el puesto de la esquina",
				"subject": "nosotros"
			},
			{
				"full": "Mi hermana está comiendo una quesadilla de flor de calabaza",
				"blanked": "Mi hermana está ____ una quesadilla de flor de calabaza",
				"subject": "ella"
			},
			{
				"full": "Los niños siguen comiendo elotes en la plaza",
				"blanked": "Los niños siguen ____ elotes en la plaza",
				"subject": "ellos"
			}
		],
		"participle": [
			{
				"full": "Nunca he comido chapulines",
				"blanked": "Nunca he ____ chapulines",
				"subject": "yo"
			},
			{
				"full": "Espero que ya hayas comido",
				"blanked": "Espero que ya hayas ____",
				"subject": "tú"
			},
			{
				"full": "Ya hemos comido en esa fonda varias veces",
				"blanked": "Ya hemos ____ en esa fonda varias veces",
				"subject": "nosotros"
			},
			{
				"full": "Cuando llegamos a la fiesta, los niños ya habían comido",
				"blanked": "Cuando llegamos a la fiesta, los niños ya habían ____",
				"subject": "ellos"
			},
			{
				"full": "¿Alguna vez has comido una torta ahogada?",
				"blanked": "¿Alguna vez has ____ una torta ahogada?",
				"subject": "tú"
			}
		],
		"indicative": {
			"present": [
				{
					"full": "Yo como fruta todos los días",
					"blanked": "Yo ____ fruta todos los días",
					"subject": "yo"
				},
				{
					"full": "Nosotros comemos juntos los domingos",
					"blanked": "Nosotros ____ juntos los domingos",
					"subject": "nosotros"
				},
				{
					"full": "¿Comes tus tacos con salsa verde?",
					"blanked": "¿____ tus tacos con salsa verde?",
					"subject": "tú"
				},
				{
					"full": "Mi papá come chilaquiles los sábados",
					"blanked": "Mi papá ____ chilaquiles los sábados",
					"subject": "él"
				},
				{
					"full": "¿Ustedes comen en la fonda de la esquina?",
					"blanked": "¿Ustedes ____ en la fonda de la esquina?",
					"subject": "Uds."
				}
			],
			"preterite": [
				{
					"full": "Ayer comí con mis amigos",
					"blanked": "Ayer ____ con mis amigos",
					"subject": "yo"
				},
				{
					"full": "Ellos comieron antes de salir",
					"blanked": "Ellos ____ antes de salir",
					"subject": "ellos"
				},
				{
					"full": "¿Comiste pozole en la fiesta?",
					"blanked": "¿____ pozole en la fiesta?",
					"subject": "tú"
				},
				{
					"full": "Mi hermana comió una torta de milanesa",
					"blanked": "Mi hermana ____ una torta de milanesa",
					"subject": "ella"
				},
				{
					"full": "El domingo comimos barbacoa en el mercado",
					"blanked": "El domingo ____ barbacoa en el mercado",
					"subject": "nosotros"
				}
			],
			"imperfect": [
				{
					"full": "De niño, comía en casa de mis abuelos",
					"blanked": "De niño, ____ en casa de mis abuelos",
					"subject": "yo"
				},
				{
					"full": "Antes comíamos juntos todos los días",
					"blanked": "Antes ____ juntos todos los días",
					"subject": "nosotros"
				},
				{
					"full": "De chico, ¿comías tamales en las posadas?",
					"blanked": "De chico, ¿____ tamales en las posadas?",
					"subject": "tú"
				},
				{
					"full": "Mi abuelo siempre comía frijoles de la olla con tortillas calientes",
					"blanked": "Mi abuelo siempre ____ frijoles de la olla con tortillas calientes",
					"subject": "él"
				},
				{
					"full": "Mis primos comían esquites al salir de la escuela",
					"blanked": "Mis primos ____ esquites al salir de la escuela",
					"subject": "ellos"
				}
			],
			"future": [
				{
					"full": "Mañana comeré en casa",
					"blanked": "Mañana ____ en casa",
					"subject": "yo"
				},
				{
					"full": "El domingo comeremos con la familia",
					"blanked": "El domingo ____ con la familia",
					"subject": "nosotros"
				},
				{
					"full": "¿Comerás con nosotros después del partido?",
					"blanked": "¿____ con nosotros después del partido?",
					"subject": "tú"
				},
				{
					"full": "Mi hermana comerá en la fonda durante su hora de comida",
					"blanked": "Mi hermana ____ en la fonda durante su hora de comida",
					"subject": "ella"
				},
				{
					"full": "Los invitados comerán mole después de la ceremonia",
					"blanked": "Los invitados ____ mole después de la ceremonia",
					"subject": "ellos"
				}
			],
			"conditional": [
				{
					"full": "Yo comería más verduras si supiera prepararlas",
					"blanked": "Yo ____ más verduras si supiera prepararlas",
					"subject": "yo"
				},
				{
					"full": "Nosotros comeríamos afuera si hiciera buen tiempo",
					"blanked": "Nosotros ____ afuera si hiciera buen tiempo",
					"subject": "nosotros"
				},
				{
					"full": "¿Comerías tacos de lengua si te invitara?",
					"blanked": "¿____ tacos de lengua si te invitara?",
					"subject": "tú"
				},
				{
					"full": "Mi hermano comería pozole todos los días si pudiera",
					"blanked": "Mi hermano ____ pozole todos los días si pudiera",
					"subject": "él"
				},
				{
					"full": "Mis primos comerían en el mercado si tuvieran tiempo",
					"blanked": "Mis primos ____ en el mercado si tuvieran tiempo",
					"subject": "ellos"
				}
			]
		},
		"subjunctive": {
			"present": [
				{
					"full": "Espero que comas bien durante el viaje",
					"blanked": "Espero que ____ bien durante el viaje",
					"subject": "tú"
				},
				{
					"full": "Es importante que comamos antes de salir",
					"blanked": "Es importante que ____ antes de salir",
					"subject": "nosotros"
				},
				{
					"full": "Mi mamá quiere que coma antes de irme",
					"blanked": "Mi mamá quiere que ____ antes de irme",
					"subject": "yo"
				},
				{
					"full": "Mi tía prefiere que su hijo coma en casa",
					"blanked": "Mi tía prefiere que su hijo ____ en casa",
					"subject": "él"
				},
				{
					"full": "Les traje unas tortas para que coman en el camino",
					"blanked": "Les traje unas tortas para que ____ en el camino",
					"subject": "Uds."
				}
			],
			"imperfect": [
				{
					"full": "Mi abuela quería que comiera un poco más",
					"blanked": "Mi abuela quería que ____ un poco más",
					"subject": "yo"
				},
				{
					"full": "Si comiéramos más temprano, tendríamos tiempo para pasear",
					"blanked": "Si ____ más temprano, tendríamos tiempo para pasear",
					"subject": "nosotros"
				},
				{
					"full": "Te traje una torta para que comieras algo antes del partido",
					"blanked": "Te traje una torta para que ____ algo antes del partido",
					"subject": "tú"
				},
				{
					"full": "Mi tía quería que su hijo comiera antes de ir a la escuela",
					"blanked": "Mi tía quería que su hijo ____ antes de ir a la escuela",
					"subject": "él"
				},
				{
					"full": "Les servimos el pozole temprano para que comieran antes de la posada",
					"blanked": "Les servimos el pozole temprano para que ____ antes de la posada",
					"subject": "Uds."
				}
			]
		}
	}
}
```
