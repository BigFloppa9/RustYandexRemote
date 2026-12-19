# Writing modules

**English** · [Русский](ru/MODULES.md)

A module is a script (`.sh`, `.py` or a binary) with a header the bot reads when you upload the file in **My functions → Upload script**. Without a header it still works: the name comes from the file name.

## Header

Lines of the form `# meta field: value` in the first 80 lines.

| Field | Meaning |
| --- | --- |
| `name` | Name on the button and the card, up to 40 characters |
| `version` | Version shown on the card. For Python files `__version__ = (1, 2, 3)` is read too |
| `developer` | Author (`author` also works) |
| `description` | Text under the name |
| `words` | Voice words, comma separated. After "Alice, …" the phrase must match a word exactly. Needs voice triggers on and the module enabled |
| `silence` | `yes`: mute the speaker when the module starts by voice |
| `confirm` | `yes`: ask before starting from a button |

The field names match Heroku modules, so a Heroku header is read as it is. A Python file with `class …(loader.Module)` also gives its `strings["name"]`, `__version__` and the class docstring. Such a module cannot run on the speaker (it needs the Heroku runtime), so it is added switched off with a note.

## Config

Lines `# cfg KEY | type | default | description`, up to 12.

| Type | Value |
| --- | --- |
| `bool` | on or off, the script gets `1` or `0` |
| `int` | a whole number |
| `text` | a string |
| `secret` | a string hidden in the menu (`hidden` also works) |

The module card gets a **Module config** button. Tap a parameter to change it; send `-` to return the default. The script receives every value as `CFG_<KEY>`. Repeat the defaults in the script so it also runs without the bot.

```sh
#!/bin/sh
# meta name: Greeting
# meta version: 1.0.0
# meta words: say hello
# cfg GREETING | text | Hello | The phrase to print
# cfg REPEAT | int | 1 | How many times
GREETING=${CFG_GREETING:-Hello}
REPEAT=${CFG_REPEAT:-1}
i=0
while [ "$i" -lt "$REPEAT" ]; do
    echo "$GREETING"
    i=$((i + 1))
done
```

Uploading a file with the same name again updates the module: the name, version, description and config list are taken from the new header, while enabled state, voice words, mute, confirmation and config values stay.

## Rights

In **Access → a role → Rights by module** the owner chooses, per module and per role, whether it can be **run** and whether it can be **configured** (the card, config, words, command and deletion). If **My functions** is off for a role, it has no modules at all. Without a choice a module can be run and cannot be configured. An admin changes these rights only for users and only the ones the admin has. Voice triggers belong to the owner: the speaker cannot tell who is talking.

Configuring includes changing the command, so grant it only to people you trust with a shell on the speaker.

## The speaker's environment

BusyBox: no `curl`, no `timeout`, use `wget -q -T 5` for the network. The bot shows the output and waits up to 30 seconds (60 by voice), so start anything longer in the background. A template with every field is sent to the chat by the link in the upload prompt.
