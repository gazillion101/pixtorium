# Russian (ru) site translation notes

Register: polite plural "вы" (as in the app glossary); imperatives plural polite; "е" is written for "ё". Quotes «…». Terms follow `locales/glossary/ru.md` and `locales/ru.po` (слой, слой-маска, кисть, История, Стили for Looks, помощник, агент, Выделить объект / Удалить фон / Удалить предмет, Размытие объектива, Увеличить (ИИ)).

## Search phrases chosen
- Landing (`site.title`): «Бесплатный фоторедактор онлайн с ИИ: Pixtorium в браузере и на ПК».
- free-photoshop-alternative: «Бесплатный аналог Photoshop…» (title/h1); description and keywords also use «Фотошоп» (аналог Фотошопа), since people type both.
- paint-with-any-effect: «Рисуйте любым фильтром или эффектом…»; keywords «рисовать фильтрами, фильтры кистью».
- ai-agent-image-editor: «Графический редактор для ИИ-агента: MCP для Claude Code и Codex».
- remove-background-offline: «Удалить фон с фото на своем компьютере, бесплатно» (h1 «Удалить фон без интернета»).
- linux-image-editor: «Современный графический редактор для Linux с локальным ИИ».
- dl: «Скачать Pixtorium для Windows, macOS и Linux».

## Terminology decisions
- "on-device AI" -> «локальный ИИ» (short, and what people say); "on your computer" stays «на вашем компьютере».
- "chat model" -> «чат-модель»; "picture model" -> «модель изображений»; the app's "Pictures" section is «Изображения».
- "desktop app" -> «приложение для компьютера»; nav "Desktop" -> «Компьютер».
- "Looks" -> «стили» (as the app); "layer styles" -> «стили слоя».
- "Photoshop-like clone" -> «клон Photoshop».
- Menu paths use the app's Russian names (Агенты › Добавить в Claude Desktop, Правка › Генеративная заливка, Файл › Новое по описанию).

## For a reviewer to check first
- "Photoshop" vs «Фотошоп»: titles use Photoshop (Latin), description/keywords add the Cyrillic form.
- «ПК» in `site.title` (to save length) vs «компьютер» elsewhere.
- Windows SmartScreen and macOS dialog strings (`dl.first.*`) are my recollection of the Russian system wording: «Windows защитила ваш компьютер», «Выполнить в любом случае», «Конфиденциальность и безопасность», «Всё равно открыть» (the site follows the glossary's е-for-ё rule everywhere, so «Все равно открыть» is written without ё although the system dialog shows ё; check).
- "Where it comes from" topic section (`s3.p1`): kept without naming the predecessor, as in English.
- `cmp.r1.pm`: «$49.99 разово или $12.99 в месяц в комплекте».

## English that may be unclear
- `cmp.note` "A dash means we found no such thing." The Russian says «Прочерк…»; fine if the table uses a dash.
- `q1.p2`: "which need no chat model" attaches ambiguously; translated as the three commands needing no chat model.
