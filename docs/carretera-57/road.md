# Daylight, danger and loss

[La 57](README.md) · rules for a first playable trip

**Kevin drives while you work.** The main travel decision happens at a turnoff. Do we lose half an hour here, or can we make the next stop with what we have?

## Signal is known only here

The phone shows **Online** or **No signal**, then **Con señal** or **Sin señal** after Frontera. No advance warning when service will drop. Once it drops, the player has no idea where or when it will return. Stop offering homework until the phone actually reconnects. Report the change at that moment.

Keep future coverage out of maps, signs, job listings, help, route previews, walking options and estimated earnings. Show distances to physical places and estimates of daylight and fuel. A town, tire shop or job never promises a connection. Vary the gaps across trips and save the hidden coverage for the current run. Reloading cannot change it. The same rules apply in a car and on foot.

## One clock

Start at 07:00 on December 14. For the prototype, use a consistent 07:00–17:00 daylight window on the trip clock. Treat 17:00 as night. Leave time zones and changing sunrise times out of the first test. The existing journal has dates of its own. Let its prompts remain available independently of how many travel days the run takes.

| Activity | Simulated time | Motion and money |
| --- | --- | --- |
| Answer or pass while moving | 2 min | Kevin drives 3 km, burning about 0.202 L. Pay every correct answer. |
| No signal or between offers | Actual travel time at 90 km/h | Continue automatically. Show a turnoff, hazard or change of signal only as it occurs. |
| Stuck in traffic | 2 min per answer or pass | Burn 30 mL and move 0 km. Homework pays with service. Offline practice pays zero. |
| Pull in, voluntarily or otherwise | 30 min once | Stationary. Combine shopping, refueling, bills and check-in. Buying nothing still costs the half hour. |
| Answer while parked with signal | 2 min extra | Same pay per correct answer. Fuel and odometer stay put. |
| Local shift | 2 hours per job, plus the visit | Charge once on acceptance. Settle pay under the [job rules](jobs.md). No driving or fuel burn. |
| Book a room | Rest until next 07:00 after service | Pay once at the stop. Protect both travelers overnight. |
| Walk | 15 min/km | No gas used. Track the walkers separately from the car. |

**Time advances through play.** No real-time countdown. Show the price before input. Typing slowly, checking a correction, opening the map or closing the game cannot cost daylight. An online homework answer while moving uses two minutes of driving even if it takes ten real minutes to type. A correct homework puzzle pays once on completion. An incorrect submission or giving up advances the clock without paying.

Use integer seconds and tenths of a kilometer. Keep any partial travel time through interruptions. At 90 km/h each 0.1 km takes four seconds. Check the current signal when offering homework. Resolve signal changes at turn boundaries so an offer never reveals a coming outage. If fewer than two minutes remain before a turnoff or border crossing, drive that short remainder automatically. The 1.5 km bridge takes one minute with no assignment. A crossing changes prices and language without imposing a pit stop. Daylight and hazard boundaries can fall inside a turn. Split exposure at the boundary.

At a hazard interrupt, keep the submitted result and its payment once. Pause motion at the incident, account for distance and fuel actually used, then finish any remaining drive time after a simple delay. Cancel the remaining drive if the car is lost or the run ends. A turnoff never passes while the player is in a menu. On a long quiet stretch announce elapsed time, approaching night and the next decision. Never jump past an available stop or a danger warning.

## Why a half hour matters

Leave New Orleans at 07:00. The next 872.1 km take 9 h 41 min 24 s of driving. The tank forces a stop after 436 km. At 11:50 the turnoff screen can show two plans.

| Choice at the pump | Expected result without other delays |
| --- | --- |
| Fill up and continue | Reach San Antonio at **17:11**, including the 30-minute stop. Spend the last 11 min 24 s exposed to impaired drivers. |
| Fill up, eat and book a room | Pay another USD 70 for the room. Leave at 07:00 tomorrow. Reach San Antonio at **11:50** in daylight. |

If the pair stays to answer 20 more questions, add another 40 minutes to the first plan. Warn again before returning to the road. Bundling purchases in a single visit protects daylight. Every subsequent visit costs another 30 minutes.

## Traffic jams

Try a **0.03% chance per kilometer driven in the US and 0.15% in Mexico**. This is the same roll with five times the probability. These are game settings. With unequal distances on the two sides, the total number of jams per trip will have a different ratio. Expect about 0.63 on the US portion and 1.85 between Frontera and Cuernavaca.

Check once at each new whole kilometer reached by car. Use the country at that marker. Record the last check and the result. No checks per question, while parked, on foot or while stuck. When a jam starts, save its location, the remaining drive interrupted by the event, and a duration drawn once. Try 20 minutes (60%), one hour (30%) or three hours (10%). Keep coverage tied to location.

| During a one-hour jam | With internet | Without internet |
| --- | --- | --- |
| Activity | Student homework at the normal rate | Optional notebook practice from local questions |
| 24 correct out of 30 attempts | USD 24 or MXN 432 | Zero, including after reconnecting |
| Time, distance and fuel | 60 min, 0 km, 0.90 L burned | 60 min, 0 km, 0.90 L burned |
| Learning | Normal evidence | Same evidence, including job eligibility |

Each two-minute turn burns 30 mL at an assumed idle rate of 0.90 L/h. A wrong answer or a pass uses the same time and fuel. Allow *Wait it out* to consume the remaining delay without income, stopping at any warning or fuel emergency. Loading, reading help and thinking at the keyboard freeze the simulation. Answering faster in real life cannot clear traffic sooner.

A jam offers no shopping, room or local shift and adds no 30-minute pit fee. While stationary, suspend moving-road hazards. If sunset passes, warn about the new risk before motion resumes. When the line clears, restore any interrupted drive remainder exactly once. Recompute range and arrival time. No catch-up kilometers. A lost signal cannot turn an existing payment into unpaid practice, and reconnecting cannot turn practice into back pay.

**Test the same jam with two hidden signal states.** After leaving A in the [sample trip](economy.md), force a one-hour jam. The arrival in San Luis Potosí moves from 16:47 to 17:47 and the fuel reserve falls from 1.422 L to 0.522 L. Thirty offline questions can help with job eligibility and earn nothing. With service, 24 correct answers earn MXN 432. In both cases the last 47 minutes of the drive are now after dark.

**If idling cuts into the fuel needed for the next pump**, update the range warning. Stop the engine at zero. Track exact idle seconds and cap the burn at the remaining fuel. No negative tank or free travel. Once the queue moves, use a forced roadside assistance stop if the car cannot reach the next pump. Add 30 minutes, supply enough fuel to reach that pump plus 1 L within capacity, and bill local fuel price plus USD 20 or MXN 360 for the call. Allow an outstanding bill until the next serviced stop. Only transact at that forced stop. A three-hour jam costs up to 2.70 L and can push the sample pair into night even after a successful shift.

## Wrecks and blowouts

**Any wreck is game over for this version.** Resolve that first. A wreck cannot trigger a tow, repair, replacement car or walk to the next town. A blowout without a wreck is recoverable. Freeze the car at the failure point, preserve its fuel and pause any interrupted drive. Treat the breakdown as a single forced pit stop, including 30 minutes for service. Travel to get help and waiting for help cost additional time.

| US blowout | Mexican blowout |
| --- | --- |
| Call a wrecker. It takes **two hours to arrive**, then apply the 30-minute service time. | Both travelers walk to the nearest tire repairer, in either direction. The car stays behind. |
| Proposed total of USD 120 for the wrecker and tire service. Charge once at the breakdown stop. | Proposed total of MXN 2,100. One payment covers **both the ride back and the tire repair**. No second fare or separate walk back. |
| With service, do homework during the wait. Each answer uses two of the 120 minutes. Waiting out the rest also works. | Walk at 4 km/h. For testing, use 40 km/h for the return ride, with the repair work included in the 30-minute stop. |

For Mexico, place *vulcanizadoras* approximately **20–30 km apart** along the road. Measure to the nearest shop ahead or behind. Let the player choose on a tie. With shops 24 km apart and a failure 4 km before the next one, the walk takes an hour, the ride back six minutes. The *vulcanizador* brings both travelers back to the disabled car. Only the pair’s own driving adds to its odometer or burns its gas. Resume from the failure point, even if they walked past a milestone.

Pay at the shop before the return ride. If the shop shares a stop with a restaurant, work there during the same visit. Coming back later in the repaired car to use the pump is a new 30-minute visit. The repairer can be located independently of mobile service. For the US prototype, dispatch the wrecker even if the homework connection is down. If the pair is short, carry the unpaid wrecker balance to the next stop. The full fee remains due.

### Short of cash

Show options that actually exist at the current location. If there is no eligible job and no signal, the pair can walk toward another business. Show the walking time and direction, with the car and any outstanding repair kept in place. Update the phone only when the walkers reach each point. Allow turning back. A further visit costs another 30 minutes. Pay the repairer at the original shop once the pair has earned enough. Never promise a connected refuge or provide a search button that reveals the distance to service.

When building a run, check privately that each forced stop has a reachable way to earn even after a failed shift. Keep this check out of the UI. A completed or failed job cannot be replayed for emergency money.

## Give each stretch a different warning

These are **fictional encounter rates for game balance**. They describe this story’s snowstorm, traffic and individual encounters. They are not travel advice or estimates of crime, road conditions or police behavior in real places.

| Where | Daylight | After dark | Visual warning |
| --- | --- | --- | --- |
| Tennessee and Alabama, until the Alabama state line on the way out | Snow, no random crash in the first test | **30% per driving hour** of hitting ice and wrecking. Game over. | Snow collecting on the shoulder. The last heated room ahead. |
| After leaving Alabama to Frontera | Ordinary traffic | **5% per driving hour** of a drunk driver hitting the car. Game over. | A car weaving across the lane markings. |
| Nuevo Laredo through Monterrey | Police may stop and fine them | **0.05% per driving hour** of a narco encounter | A patrol car during the day. A warning about making the next town before dark. |
| Beyond Monterrey through the approach to Querétaro | Same police rule | **0.40% per driving hour**, still rare | The last lit parador before a long stretch. |
| Querétaro through Ciudad de México | Same police rule | **0.05% per driving hour** | Lights of the capital ahead. |
| Ciudad de México to Cuernavaca | Same police rule | **0%** for this encounter | The last leg is quieter. |

Assign risk by position, even if the player passes a city without stopping. Use the Alabama exit as a separate authored route marker between Tuscaloosa and New Orleans. Don't switch hazards in Tuscaloosa or wait until Louisiana. Pick the precise marker when mapping the route for implementation.

**Cold rule.** Tennessee and Alabama are too cold for a voluntary stop at night. Close ordinary nighttime turnoffs and forbid sleeping or waiting in the car. Offer a heated room before sunset. Checking in before 17:00 is safe even if service ends after dark. If still moving at night, Kevin continues with the ice risk. Reserve a forced, staffed fuel stop if continuing would otherwise empty the tank. This emergency exception costs 30 minutes and allows fuel only, with the unpaid amount carried to the next stop if necessary. Never offer a free wait until sunrise.

**Overnight stops.** A service visit buys time for purchases and work. It does not include a free overnight stay. At closing, offer a room or the road, with the time and cost of each. If a player cannot pay, allow work to settle the shortfall at a connected stop. Stop offering ordinary parked assignments once the bill is covered after closing.

**Police.** While driving in Mexico in daylight, try 4% per driving hour. A pull-over is a forced 30-minute stop and a MXN 360 fine. Show the reason in the scene and issue a receipt. Allow the unpaid portion to be settled at a later stop if short. No negative balance. Clear outstanding fines to finish at Cuernavaca. Recompute the arrival forecast immediately. A delay can put the last few kilometers after dark.

**Narcos.** Only roll while driving at night in the indicated areas. After a hit, draw one outcome. Keep the scene brief and non-graphic.

| Conditional chance | Consequence |
| ---: | --- |
| 94.9% | They take all cash. Kevin keeps the car and the fuel in it. |
| 5.0% | They take the car and its contents. Kevin and the player must walk. Keep the phone and whatever is in their pockets. |
| 0.1% | The pair saw too much and are killed. Game over. |

Theft is a loss imposed by an encounter. There is no purchase prompt or roadside spending. Treat a surviving encounter as a forced stop with the same 30-minute delay. At the highest rate the fatal branch is about **four per million exposed driving hours**. Develop and test it with forced scenarios. Keep it out of the tutorial.

## Resolve exposure and recovery

- Apply risk to elapsed driving time only. For hourly probability p and t exposed seconds use 1 − (1 − p)^(t/3600). Split on region, sunrise, sunset and mode changes. Two hours of icy driving give 51% wreck risk. Eleven minutes and 24 seconds of impaired-driver exposure give about 0.97%.
- Draw and persist a random exposure threshold for each encounter process. Accumulate −ln(1 − p) × t/3600 until it reaches that threshold, then resolve at the crossing. Use a fresh exponential threshold of mean one after an event. Pausing, splitting a turn, missing an answer or reloading cannot reroll a stretch. No driving hazards accrue while parked, sleeping or on foot.
- **Robbed.** Resume with the same position and gas. Earn from the next connected assignment, take a qualified job, or [walk to another business](#short-of-cash). Keep outstanding bills. Never charge for a second visit just to reopen the same shop screen.
- **Car stolen.** This is theft of a working car. Cancel automatic driving and walk to a staffed stop. Show distance and time only. Walk at 4 km/h. Mark the lost boxes in the ending. At the stop Paul can arrange a replacement for MXN 1,800 with a full tank. The visit costs 30 minutes. If the pair is short, use the same local earning options as above. Continue south from the stop. If the apartment is closer, walk to Paul first. The trip still requires Cuernavaca.
- **Game over.** Show cause, time, location and the last safe choice. End the run. Offer a new trip from Knoxville with the starting budget and car. Preserve language history, accepted corrections and the journal. No checkpoint resurrection, automatic restart or deletion of learning history.

A few cities from the current itinerary are hundreds of kilometers apart. Before shipping, add optional signed services where a player otherwise lacks a fair warning or a daylight lodging choice. Include extra turnoffs in the clock and fuel tests. Keep them distinct from the city banners.
