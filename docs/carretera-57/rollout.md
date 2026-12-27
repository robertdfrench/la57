# Terminal experience and rollout

[La 57](README.md) · implementation plan for a later change

## What the player sees

Use the [opening screen](README.md#opening-screen) once to establish the tutoring scheme and Kevin’s lack of Spanish. Skip dialogue entirely. No student messages, speech bubbles, conversations with employers or translations from Kevin. Keep game information in the scene, signs, menus and receipts. Use English interface text through Laredo and Mexican Spanish after Frontera. Keep the original question format and any English cues required by the exercise.

### In motion

```text
La 57       Knoxville → Tuscaloosa      07:02     Sunset 17:00
USD 13.00   Range 562 km                3.0 km    Online

Homework                                              USD 1.00
```

### Stuck in traffic without service

```text
La 57       Rumbo a San Luis Potosí     14:15     Anochece a las 17:00
MXN 22      Tráfico detenido            16.8 L    Sin señal

Práctica sin pago
El coche sigue gastando gasolina.

[Practicar]    [Esperar]
```

Show the current connection in text. Never show the next signal location, a timer for the outage, the likely number of paid questions on a stretch or connectivity badges on destinations. Keep arrival estimates for physical stops and daylight warnings. In narrow terminals wrap the route first. Preserve the payer or unpaid status, time, cash and range.

### Mexican blowout

```text
La 57        Llanta reventada           10:04     Sin señal
MXN 2,162    Coche detenido             7.262 L

Vulcanizadora más cercana               4 km adelante
Tiempo a pie                            1 h

[Ir a pie]
```

```text
Vulcanizadora                           11:04     Sin señal
Reparación y traslado al coche          MXN 2,100
Comida para dos                         MXN   160
Gasolina prevista · 10 litros           MXN   240
Total previsto                          MXN 2,500
Te faltan                               MXN   338

[Ver trabajo en la fonda]   [Pagar reparación]   [Cambiar plan]
```

The quote distinguishes an estimated later fill-up from the repair payment. The player must bring the repaired car to the pump before purchasing gas.

### Shift

```text
Fonda        Turno de 2 horas            MXN 360 por turno
5 o más aciertos                         Pago completo
5 o más errores                          Despido · MXN 18
5 errores seguidos                       Expulsión sin pago

Inicio 11:04 · Fin 13:04 · 30 min de parada aparte
[Aceptar turno]   [Volver]
```

For an ineligible player, replace acceptance with the missing abilities. During a shift show the current situation, numbered actions, position in the shift, consecutive mistakes and time. The [examples and outcome table](jobs.md) are the grading reference. At the fifth consecutive mistake end the shift immediately. Display one result and one settlement. Never show a per-question wage here.

## Remove learning mechanics from the interface

| Current surface | Replacement |
| --- | --- |
| Health, score, streak emoji, level refill and restart | Cash, distance, range, time and receipts. City banners mark arrivals. |
| Review countdown, totals and empty queue | Payment or correction, next assignment, or an actionable connection or work status |
| F7 explanation | Language help, useful writing excerpts and related skills. Omit scheduling reasons. |
| Reviews, card disputes, correction queues and retirement prompts | Homework, question details, report an issue and journal feedback. Preserve keyboard and mouse access. |
| CLI help, loading messages, empty states, errors and fallback text | Use the trip title and activity names. Remove internal IDs, health and repetition terminology in both languages. |

Keep exercise selection internal. Preserve synonyms, sentence feedback and all existing question formats for ordinary coursework. Developer inspection may expose internal state. No gameplay screen needs it.

## What has to change together

1. **Separate learning from travel.** [Course recording](../../src/course.rs) currently awards distance for correct answers and puzzles. [Review](../../src/review.rs) applies points and streaks. Preserve grading and adaptive turns for homework and offline practice. Replace game effects with a single action that advances the clock, applies motion and settles any homework payment. Unpaid practice stays unpaid on dispute or reconnection. A successful dispute over homework settles the original offer once without extra travel.
2. **Keep job situations separate.** Read learning evidence at hiring. Use a distinct local bank of one-time situations and actions. Only the shift record changes on a job answer. Never call course grading or admission, generate reviews, write correction cards or increment adaptive turns. Save the employer, situation IDs, choices, used situations, totals, consecutive errors, time already charged and settlement. Resuming cannot charge another two hours, draw a new situation or pay twice.
3. **Save the trip atomically.** Store the car and travelers’ positions separately, time, mode, fuel, cash, currency, bills, current visit, repair stage, ride and wait time, exposure thresholds, traffic, hidden coverage, interrupted travel and run outcome. Save with the course using the existing lock and atomic replacement. A reload cannot add a stop, pay twice, reroll an encounter or reveal signal ahead.
4. **Drive the route by position.** Keep separate markers for city arrivals, Frontera, turnoffs and hazards. Preserve [city artwork](../../data/level-banners.txt) and [trip vocabulary](../../src/course/trip.rs). Audit existing journal scenes and generated instructions before displaying them. Remove any premise that Kevin speaks or teaches Spanish and avoid dialogue. The move in Ciudad de México unlocks the required final leg. Only arrival in Cuernavaca with bills settled completes the trip.
5. **Support offline play.** Bundle eligible questions, accepted answers, directions, feedback and all job decisions. Local work and traffic practice must function without an external tutor call. Keep payment context separate from question identity.
6. **Replace the UI together.** Cover [rendering and input](../../src/study_ui.rs), [shortcuts](../../src/study_ui/shortcuts.rs), [puzzle screens](../../src/study_ui/puzzle.rs), banners and [CLI help](../../src/main.rs). Remove zero-health rollback on save and load. Keep the command and save path compatible as the title changes.

## Save policy to test

For an existing course without trip state, retain learned material, submissions, accepted disputes and route distance. Start at that position at 07:00 with a full tank and a one-time allowance of USD 120 or MXN 2,160 according to location. Mark previously passed events resolved. A save at Ciudad de México still needs Cuernavaca. Honor completion at the final existing route marker. Never derive money from health.

Any wreck ends the run immediately. On choosing a new trip, reset travel state to Knoxville, 38 L and USD 12. Keep learning records and journal history. Do not reconstruct mileage from old successes. The explicit clear command remains separate. Prefer additive save fields. If implementation breaks backward compatibility of the on-disk card format, bump the minor version and reset the patch in both Cargo files per [AGENTS.md](../../AGENTS.md). This draft changes no saved data.

## First playable tests

| Scenario | Pass condition |
| --- | --- |
| Two moving turns, one wrong | Equal motion and fuel. Only the correct homework answer pays. No charge for thinking or pausing. |
| New Orleans fork | One visit with three purchases consumes 30 minutes. Driving through reaches San Antonio at 17:11. A room avoids that night exposure. |
| Two runs with different future coverage | Until actual signal differs, all player-visible maps, listings, directions, budgets and activity choices are identical. |
| Two one-hour jams | Same idle burn, lost daylight and zero distance. Pay only with service. Offline practice can qualify a worker. Reload halfway and finish once. |
| Job eligibility and isolation | Withhold one required sense and reject the hire. After earning it normally, complete a shift. Course history, queues and adaptive turns remain unchanged during the shift. No situation repeats. |
| Job timing | A stop with one job costs 150 minutes including a single 30-minute visit. Verify the same time after firing, early expulsion or reload. Declining at the stop costs only the visit. |
| Job settlements | Test 5/9 correct, 4/9 with distributed mistakes, five misses from the start and five misses ending on decision nine. Save after four misses. Resume and verify immediate expulsion on the fifth. |
| US blowout | Wrecker arrives at exactly two hours. One service interval and one charge. Reload during the wait. |
| Mexican blowout | Test a nearer shop behind, ahead and equidistant. Both walk. A single fee buys the ride and repair. Reload on the return trip. Car position and fuel stay unchanged throughout. |
| Wreck or theft | A wreck always ends play. A stolen car leads to walking. No repair or rental option appears after a wreck. |
| Old saves and final leg | No victory at the apartment. Complete the trip at Cuernavaca, including after a reload. |
| Both UI languages | Inspect help, corrections, disputes, custom questions, reading, puzzles and completion for dialogue, signal spoilers, health and scheduling text. |
