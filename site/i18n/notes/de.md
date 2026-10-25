# German (de) site translation notes

Register: formal "Sie", as in the app glossary (locales/glossary/de.md). Menu paths and command names copied from locales/de.po
(Agenten › KI-Agenten bearbeiten lassen, Zu Claude Desktop hinzufügen, Hintergrund entfernen, Motiv auswählen, Objektauswahl,
Tiefenunschärfe, Generatives Füllen/Erweitern, Neu aus einer Beschreibung, Himmel auswählen, Kante verbessern).
Terms: Ebene, Ebenenmaske, Pinsel, Protokoll (History), Füllmethode, Deckkraft, Bedienfeld, Assistent, KI-Agent, Bildmodell/Chat-Modell.

Search phrases (title, first words):
- landing: "Kostenlose Bildbearbeitung online und auf dem Desktop" (also "Bildbearbeitung online kostenlos" in keywords)
- free-photoshop-alternative: "Kostenlose Photoshop-Alternative ..."
- paint-with-any-effect: "Mit jedem Filter und Effekt malen ..." (no strong German search phrase; "Filter mit Pinsel auftragen" in keywords)
- ai-agent-image-editor: "Bildeditor mit MCP-Server: Ihr KI-Agent bearbeitet Bilder"
- remove-background-offline: "Hintergrund entfernen ohne Upload ..." (the common query)
- linux-image-editor: "Moderner Bildeditor für Linux ..."
- download: "Pixtorium herunterladen für Windows, macOS und Linux"

For a reviewer to check first:
- Keywords use natural German capitalization (nouns capitalized), not lowercase.
- "Offene Beta" for "open beta" (could be "öffentliche Beta"); "Credits" kept in cmp.r2.ps.
- Prices written German-style: "49,99 $" (cmp.r1.pm, cmp.r1.ps); the guide said keep $ amounts as written, so check the style is acceptable.
- "Freistellen/Freisteller" used for cut-out (Adobe term); "Tiefenschärfe" for depth of field vs the app's "Tiefenunschärfe" for Lens blur.
- hero.h1 "Der Bildeditor, mit dem Sie reden können." and the "ist ... Beta: Rechnen Sie mit Ecken und Kanten" rendering of "expect rough edges".
- Windows SmartScreen and macOS dialog strings are written from memory of the German system UI; verify wording ("Dennoch öffnen", "Weitere Informationen", "Trotzdem ausführen").
- about.lineage: "hat ideelle Wurzeln in" for "ideologically rooted in".

English source oddities: "Light" in f3.p/s1.i3 is the adjustment name (translated Licht); "cmp.r1.pm: $49.99 once, or $12.99 a month in a bundle" lacks the product names, so context is unclear.
