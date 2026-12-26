# Where this comes from

`src` began as [PixelPerch](https://github.com/Rover1218/PixelPerch) 1.2.9, commit `a4e3c562fc64e84ddf44fce006880c5f645f807d`, by
Rover1218, under the MIT licence (`LICENSE`), in the shape rustyfiles' pull request
[2838](https://github.com/gelenmedya/rustyfiles/pull/2838) by wirdes gave it (HyperGlass behind the island).

`vendor/rf-glass` is rustyfiles' HyperGlass (MIT, `vendor/rf-glass/LICENSE`).

What is Wyspa's own:

- The look follows rustyfiles' `look.json`: colours, accent, font, text size, language, glass (`src/files.rs`).
- The tab row, the Music tab and the cards are drawn anew; the Files tab (`src/files.rs`, `src/jobs.rs`) is new.
- Polish.
- PixelPerch's setup, updater, Store copy and signed package are taken out (`src/setup.rs`, `src/update.rs`, `src/store.rs` are what is
  left of them). Its dock is there but never on.
