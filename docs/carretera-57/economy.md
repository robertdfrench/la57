# Travel budget and route

[La 57](README.md) · proposed numbers for a playable first pass

**How much cash should we keep in reserve?** The player can compare posted prices, fuel range and daylight. Future homework income is uncertain. Never include predicted signal, reconnection times or future paid question counts in the player’s budget.

## One fund, two people

Start with USD 12 and 38 L in a 45 L tank. Kevin contributes the car and handles the driving. Route every payment and expense through a single balance. Quote the price of feeding **both** travelers and sharing **one** room. Every transaction that takes money out of the fund happens at a pit stop.

| Item | Before the crossing | After the crossing |
| --- | ---: | ---: |
| Accepted homework answer | USD 1 | MXN 18 |
| Regular gas | USD 3.00 / US gal | MXN 24 / L |
| Meal for two | USD 26 | MXN 160 |
| One room for two | USD 70 | MXN 630 |
| Completed shift with a majority right | — | MXN 360 |
| Fired with a majority wrong | — | MXN 18 |
| Thrown out after five consecutive mistakes | — | MXN 0 |
| Blowout service | USD 120 including wrecker | MXN 2,100 including return ride |

Use **18 pesos to the dollar** throughout this draft. Store integer cents in the local currency. Convert the entire balance once at Frontera, multiplying USD cents by 18 to get centavos. The students still pay the same rate. No exchange fees or second wallet. Preserve every drop of fuel across the border.

These are fictional tuning values. For scale, [Texas weekly regular prices](https://www.eia.gov/dnav/pet/hist/LeafHandler.ashx?f=W&n=PET&s=EMM_EPMR_PTE_STX_DPG) include USD 2.474/gal on December 15, 2025. [Profeco’s December 2025 report](https://combustibles.profeco.gob.mx/qqpgasolina/2025/QQPGASOLINA_122225.pdf#page=3) shows MXN 23.59/L nationally, excluding certain border zones. The abrupt price change at the bridge is a game rule. Actual prices vary by station and date.

### Make the difference legible in Laredo

| For the same car | Texas pump | Mexican pump |
| --- | ---: | ---: |
| Price per US gallon in dollars | USD 3.00 | USD 5.05 |
| Cost of driving 100 km in dollars | USD 5.33 | USD 8.96 |
| Answers to buy 10 L, starting from zero | 8 | 14 |
| Answers to cover dinner and a room, starting from zero | 96 | 44 |

Gas costs **68% more** across the river at these prices. Rooms and meals are easier to afford. A player can save money by filling up in Texas, but still needs cash to eat. Show the comparison before the last US purchase. At the pump offer a quantity, enough to reach the next stop, or a fill-up, with cost and remaining range before confirmation.

## Travel rules

- Use 35 miles per US gallon. One US gallon is 3.785411784 L and one mile is 1.609344 km. That gives 14.880 km/L, about 6.72 L/100 km, or 669.6 km on a full tank.
- Keep the odometer in tenths of a kilometer and fuel in milliliters. For distance d in km, let B(d) be d × 1000 ÷ (35 × 1.609344 ÷ 3.785411784), rounded to the nearest mL. Burn B(end) − B(start). Splitting a leg at a story event leaves total consumption unchanged.
- Convert a pump order to mL once. Price the whole purchase at the posted rate, rounding once to cents, half up. Quote and charge the same amount. Disable zero-cost purchases, overfills and overdrafts. Show the exact shortage if fuel is insufficient. Decide from stored mL, never rounded display range.
- Kevin drives at a prototype average of 90 km/h. In moving traffic each answer, miss or pass consumes two game minutes, 3 km and about 202 mL. The same action at a stop consumes time and zero fuel. Pay for each correct homework answer. Each [local job](jobs.md) adds two hours to the visit. Settle pay once per shift. In a [traffic jam](road.md#traffic-jams), burn 30 mL per two minutes and travel zero kilometers. Keep paying for online answers. Offline practice pays zero.
- Offer turnoffs automatically. Show physical services and daylight left on arrival. Omit future connectivity. Every visit costs 30 minutes once, even if nothing is bought. Combine services in one visit. A pass spends neither time nor cash beyond driving. If the car cannot reach the next pump, Kevin pulls into this one. Don't let passing strand the car between pumps.
- Buy one meal for two per travel day, by check-in or the destination. Book a room to sleep until morning. Skipping lodging means continuing through the night and its risks. Carry any unpaid meal forward as a bill at the next stop. No automatic debits on the road. Paul hosts at the apartment. The [clock rules](road.md) cover long shifts, forced stops and time on foot.

## One trip that balances

Use the existing [route distances](../../src/course.rs) and [city banners](../../data/level-banners.txt). Add a motel and pump midway through the 872.1 km leg out of New Orleans and three fictional businesses in Mexico. Frontera is a drive-through transition.

This is a **retrospective playtest ledger**. The counts are homework results recorded after each leg. No run promises these opportunities. This example includes one Mexican blowout, no jams and no other incidents. Start at 07:00 each day. Times show arrivals rounded down to the minute. Cash and fuel show balances after that row’s activity, in USD through Laredo and MXN from Frontera. A room ends the day. Each visit costs 30 minutes. Passing a business or crossing the border adds no stop time.

| Day · arrival | Place | Odometer km | Road answers | Visit | Fuel bought | Cash left | Fuel left, L |
| --- | --- | ---: | ---: | --- | ---: | ---: | ---: |
| 1 · 07:00 | Knoxville | 0.0 | — | Start | — | 12 | 38.000 |
| 1 · 12:36 | Tuscaloosa | 504.2 | 130/168 | Meal + room | 9 gal | 19 | 38.185 |
| 2 · 12:12 | New Orleans | 973.1 | 120/156 | Meal + room | 8 gal | 19 | 36.956 |
| 3 · 11:50 | Fuel stop | 1,409.1 | 112/145 | Meal + room | 8 gal | 11 | 37.938 |
| 4 · 11:50 | San Antonio | 1,845.2 | 112/145 | Meal | 5 gal | 82 | 27.557 |
| 4 · 15:08 | Laredo | 2,097.2 | 65/84 | Room | 8 gal | 53 | 40.904 |
| 5 · 07:01 | Frontera | 2,098.7 | 0/0 | Cross | — | 954 | 40.804 |
| 5 · 09:29 | Monterrey | 2,321.8 | 45/74 | Meal + room | — | 974 | 25.810 |
| 6 · 10:04 | Blowout | 2,597.8 | 66/91 | Leave car, walk 4 km | — | 2,162 | 7.262 |
| 6 · 11:04 | A · Fonda and tire shop on foot | 2,597.8 | — | Shift + meal + repair and ride | — | 262 | 7.262 |
| 6 · 13:42 | A · Return in car | 2,601.8 | — | Gas only | 10 L | 22 | 16.993 |
| 6 · 16:47 | San Luis Potosí | 2,833.5 | 59/75 | Room | 14 L | 118 | 15.422 |
| 7 · 08:10 | B · Tienda | 2,938.5 | 25/33 | Meal | — | 408 | 8.366 |
| 7 · 09:48 | Querétaro | 3,041.0 | 25/32 | Gas only | 14 L | 522 | 15.477 |
| 7 · 11:31 | C · Fonda | 3,151.0 | 26/34 | Pass | — | 990 | 8.085 |
| 7 · 12:44 | Ciudad de México | 3,260.0 | 26/34 | Unload, stay with Paul | — | 1,458 | 0.759 |
| 8 · 07:00 | Final leg from CDMX | 3,260.0 | — | Meal + gas | 6 L | 1,154 | 6.759 |
| 8 · 08:18 | Cuernavaca | 3,333.2 | 19/24 | Finish | — | 1,496 | 1.840 |

US check — USD 12 + 539 × 1 − 38 × 3 − 4 × 26 − 4 × 70 = USD 53.

Mexico check through Cuernavaca — MXN 954 + 291 × 18 + 360 − 44 × 24 − 4 × 160 − 2 × 630 − 2,100 = MXN 1,496.

## Day six, minute by minute

The blowout happens 276 km after leaving Monterrey. At 10:04 the car stops with 7.262 L and MXN 2,162. The nearest *vulcanizador* is 4 km ahead. Both travelers walk there, arriving at 11:04. The phone has no signal at the shop.

| Time | Action | Cash remaining |
| --- | --- | ---: |
| 11:04–13:04 | Make nine decisions at the fonda next door. Six correct answers earn full pay. | MXN 2,522 |
| 13:04–13:40 | Buy lunch for two and pay the tire shop. Allow 30 minutes for the visit and repair plus six minutes for the included ride back. | MXN 262 |
| 13:40–13:42 | Drive the repaired car 4 km back to the pump. The walk and ride added zero to its odometer. | MXN 262 |
| 13:42–14:12 | Make a second stop for 10 L at MXN 24/L. | MXN 22 |
| 14:12–16:47 | Drive 231.7 km to San Luis Potosí. Earn 59 × MXN 18 and arrive with 1.422 L. | MXN 1,084 |

That last room and 14 L of fuel cost MXN 966, leaving MXN 118. Only 13 minutes of daylight remain on arrival. A one-hour jam would push arrival to 17:47.

### What if the shift goes badly?

The three purchases cost MXN 2,500. The initial shortfall is MXN 338. Even a single wrong decision can matter if it completes a run of five.

| Result | Available before purchases | Difference from the plan |
| --- | ---: | ---: |
| Majority right | MXN 2,522 | MXN 22 left |
| Fired | MXN 2,180 | MXN 320 short |
| Thrown out | MXN 2,162 | MXN 338 short |

The repair alone is affordable in all three cases. Buying only the 8.578 L needed to reach the next pump costs MXN 205.87. That still leaves a funding gap after either dismissal. The [road rules](road.md#short-of-cash) describe the available choices. Bring an extra MXN 338 in savings and the pair can skip the shift entirely, saving two hours.

### US comparison

With a blowout at 14:45, the wrecker arrives at 16:45. After 30 minutes of service the pair can drive again at 17:15, already after dark. The proposed fee is USD 120. Even 60 correct homework answers during a fully connected wait would cover only half the bill.

## First balance tests

The sample reaches Cuernavaca after **830 correct homework answers out of 1,095**, plus a single nine-decision shift. At eight real seconds per homework prompt that is about 2 hours 26 minutes, before stops and shift play. Daylight is independent of typing speed.

Replay at 55%, 75% and 95% homework accuracy under several hidden coverage patterns. Compare how often players park for homework, skip a room, get hired or need a fallback after dismissal. Track whether there is a viable way to settle the last bill without replaying a job.
