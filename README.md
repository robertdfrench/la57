# La 57

Practice Mexican Spanish with spaced repetition. Run `cargo run` to study in the terminal, or start the local web interface with:

```sh
cargo run -- web
```

Open http://127.0.0.1:5757/ in your browser. Use `--port` to choose another port. With La 57 installed, the equivalent commands are `la57` and `la57 web`.

Both interfaces use the same course and saved progress. Stop the current session with Ctrl+C before switching.

In the browser, each command shows its desktop shortcut and doubles as a touch button. Press **1–4** to select a choice and **Enter** to check it.

Each of the eleven stops has a reading goal. Study the vocabulary in both directions, practice the verb forms, and complete sentences from the passage. Answer both comprehension questions correctly to reach the next stop. The first passage has two sentences. Later passages span up to three paragraphs. Due cards from earlier stops return for spaced review. Existing saves resume at their current stop.

The route includes the online tutor in both interfaces. It uses the Codex CLI for writing feedback, adaptive practice, and card questions. Use F1 to ask about a card, F2 to work toward a writing scene, F3 for reading practice, F6 to dispute a card, and F8 to request a topic. The browser also has buttons for these actions. Saved writing drafts resume on launch. Use `--tutor` for the separate open-ended practice session. The conjugation filters select a separate drill session.

The passages, sentence blanks, English translations, and quizzes are authored in `data/route-readings.txt`. Each question lists its correct answer first in the source. The game shuffles the choices when it introduces the card. Word meanings and inflected forms come from the trip lexicon, and reverse vocabulary cues come from `data/translation-cues.tsv`.
