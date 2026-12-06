# Style

The rules the documentation follows. The rules for code are in [development](development.md#rules-for-changes).

- Help belongs in the window, next to the widget it explains: a row subtitle, a group description, a tooltip, an info popover or an empty-page status. The docs don't repeat it. They cover what the window can't: installing, setting up ClamAV, and the workflows that cross pages.
- Docs name no modules, types, functions or source files, because those go out of date quickly. Describe the behaviour, and name only what a reader types or configures: commands, flags, settings keys, NixOS options, unit names and paths on the system.
- Option and settings listings are generated when the docs site is built, from the NixOS modules, the settings schema, the list of tunable clamd settings and `lazaret --help`. The Markdown files only hold their `<!-- generated:… -->` markers; never write a listing by hand.
- Screenshots and recordings are rendered when the docs site is built and hosted on it. Never commit images.
- The README holds the pitch, a quick start and links into the docs site. It is also the site's first page, so its links and images use absolute `https://lazaret.app/` URLs.
- Commands come before their explanation. Keep paragraphs to a few sentences, use tables for options and differences, and bold labels for troubleshooting bullets.
- ClamAV's own concepts link to the [ClamAV manual](https://docs.clamav.net/) instead of being explained again.
