For the verb you are given, create a JSON object containing its conjugations in
present indicative, preterite, imperfect, future, condicional, present
subjunctive, imperfect subjunctive, as well as the gerund and past participle.
Use Mexican Spanish for the conjugations and provide five natural example
sentences in Mexican Spanish for each array. Return this object as your final
JSON response. It must comply with verbs/schema.json. If the verb you are given
is not a valid verb in Mexican Spanish, stop immediately and return an error.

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
			"Yo estoy comiendo con mis amigos",
			"El perro está comiendo su cena",
			"Estamos comiendo tacos de suadero en el puesto de la esquina",
			"Mi hermana está comiendo una quesadilla de flor de calabaza",
			"Los niños siguen comiendo elotes en la plaza"
		],
		"participle": [
			"Nunca he comido chapulines",
			"Espero que ya hayas comido",
			"Ya hemos comido en esa fonda varias veces",
			"Cuando llegamos a la fiesta, los niños ya habían comido",
			"¿Alguna vez has comido una torta ahogada?"
		],
		"indicative": {
			"present": [
				"Yo como fruta todos los días",
				"Nosotros comemos juntos los domingos",
				"¿Comes tus tacos con salsa verde?",
				"Mi papá come chilaquiles los sábados",
				"¿Ustedes comen en la fonda de la esquina?"
			],
			"preterite": [
				"Ayer comí con mis amigos",
				"Ellos comieron antes de salir",
				"¿Comiste pozole en la fiesta?",
				"Mi hermana comió una torta de milanesa",
				"El domingo comimos barbacoa en el mercado"
			],
			"imperfect": [
				"De niño, comía en casa de mis abuelos",
				"Antes comíamos juntos todos los días",
				"De chico, ¿comías tamales en las posadas?",
				"Mi abuelo siempre comía frijoles de la olla con tortillas calientes",
				"Mis primos comían esquites al salir de la escuela"
			],
			"future": [
				"Mañana comeré en casa",
				"El domingo comeremos con la familia",
				"¿Comerás con nosotros después del partido?",
				"Mi hermana comerá en la fonda durante su hora de comida",
				"Los invitados comerán mole después de la ceremonia"
			],
			"conditional": [
				"Yo comería más verduras si supiera prepararlas",
				"Nosotros comeríamos afuera si hiciera buen tiempo",
				"¿Comerías tacos de lengua si te invitara?",
				"Mi hermano comería pozole todos los días si pudiera",
				"Mis primos comerían en el mercado si tuvieran tiempo"
			]
		},
		"subjunctive": {
			"present": [
				"Espero que comas bien durante el viaje",
				"Es importante que comamos antes de salir",
				"Mi mamá quiere que coma antes de irme",
				"Mi tía prefiere que su hijo coma en casa",
				"Les traje unas tortas para que coman en el camino"
			],
			"imperfect": [
				"Mi abuela quería que comiera un poco más",
				"Si comiéramos más temprano, tendríamos tiempo para pasear",
				"Te traje una torta para que comieras algo antes del partido",
				"Mi tía quería que su hijo comiera antes de ir a la escuela",
				"Les servimos el pozole temprano para que comieran antes de la posada"
			]
		}
	}
}
```
