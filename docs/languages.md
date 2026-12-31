# Languages

TextForge follows the language of the system. Settings > Appearance > Language changes it by hand.

| Language | Status |
|---|---|
| English, German | complete |
| French, Spanish, Italian, Dutch, Polish, Portuguese (Brazil) | complete, not yet checked by native speakers |

Corrections are welcome.

## Add a language

1. Copy [`locales/en.toml`](../locales/en.toml) and name it after the language, for example `sv.toml`.
2. Set `language` in the first line to the name of the language in that language.
3. Translate the texts. Keep placeholders such as `{0}`.
4. Put the file into the folder that Settings > System > Languages opens, and start TextForge again.

Texts that are missing appear in English. A file named like a built-in language replaces single texts of it.

To make a language part of TextForge, add the file to `locales` and to `BUILT_IN` in `src/i18n.rs`.
