
## Pronominal verbs

For an infinitive ending in `se`, use the full infinitive, such as
`levantarse` or `irse`, and set `kind` to `pronominal`. The `comer`
example above shows the shared structure. Apply the following changes:

- Every finite conjugation includes the matching pronoun and a space before
  the verb, for example `me levanto`, `te levantas`, `se levanta`,
  `nos levantamos`, and `se levantan`.
- Keep the bare gerund and participle in `conjugations`, for example
  `levantando` and `levantado`. Add a top-level object named
  `pronominal_gerunds` with these five subject keys:

  ```json
  {
    "yo": "levantándome",
    "tú": "levantándote",
    "él": "levantándose",
    "nosotros": "levantándonos",
    "Uds.": "levantándose"
  }
  ```

- In finite sentence exercises, replace the pronoun and conjugated verb
  together with `____`, as in `Yo me levanto a las seis` → `Yo ____ a las seis`.
  Keep them adjacent and use the same form as in the conjugation table.
- In all five gerund sentences, blank an attached form from
  `pronominal_gerunds`, as in `Estoy levantándome más temprano` →
  `Estoy ____ más temprano`. Use that placement even in sentences where
  Mexican Spanish also allows the pronoun before the auxiliary.
- In participle sentences, keep the pronoun in front of the auxiliary and
  blank the bare participle, as in `Me he levantado temprano` →
  `Me he ____ temprano`.
- Keep the `subject` label on every example. It identifies the subject of
  the target verb, including when the subject is implicit.
