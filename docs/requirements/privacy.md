# Privacy: what the program and the site say, and what keeps it true

Status: **done** (issue #516, 2026-10-28). Asked for by artists and
photographers on Reddit: say plainly that their pictures are never used for
training.

- **PV-1 The statement.** The site's Privacy section says, in every
  language, that Pixtorium does not collect pictures and never uses them to
  train a model; that it has no analytics, crash reports or update checks;
  that the AI models it downloads run on the computer; and that a picture, or
  part of one, leaves the computer only when the person sets up an AI service
  with their own key, and then goes straight to that service, under its terms,
  never through us. (It does not speak for those services' own terms.)
- **PV-2 It stays true.** A test (`tests/network_hosts.rs`) lists every host
  the source names, each with its reason: the model downloads (their
  publishers and pixtorium.com), the AI services of the person's own keys,
  links, and this computer. A new host fails the test until it is added there
  and the statement is looked at again; a host no longer used fails it too.
- **PV-3 What the program does not do.** It has no telemetry, usage
  reporting, crash reporting, update check, account or credit system (the
  business model's prepaid credits are not built). The site's server keeps
  standard access logs for 90 days, as the Privacy section already says.
