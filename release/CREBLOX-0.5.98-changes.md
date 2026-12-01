### Added

- **Matchmaker**: a new **Best server** launch mode that lists the place's public servers, ranks them by ping with free seats breaking a tie, and joins the best one instead of whatever server Roblox assigns.
- Settings → Performance has a **Matchmaker** card: **Use the best server when I press Play** (off by default, so every Play stays a normal launch), a **preferred region** stored as a ping ceiling using the same latency bands as the server browser, and a **skipped servers** list with **Clear list**.
- **Join best server** on any game page runs the lookup on demand, and **Skip in Matchmaker** under a server row adds that server to the skip list - including the server you are already in.
- When no server qualifies, the launch falls back to a normal one and the status line says why, for example `No server qualified of 12 listed (9 full, 3 over 60 ms) - launching normally`.

Nothing is closed and nothing launches until a target server has been chosen, so a failed lookup or an empty room list never costs you the game you are in. A party host with members still coordinates one server for the whole party, as before.
