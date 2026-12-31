# Use TextForge for your text files

TextForge never changes the default program on its own. You decide.

## Windows

The installer adds TextForge to "Open with". With the portable version, do that yourself: Settings > System > Open with > Add.

To make it the default:

1. Settings > System > Default program for text files > Choose. The settings of Windows open.
2. Windows 11 shows TextForge with its file types. Click a type such as `.txt` and choose TextForge.
   Windows 10 shows the default programs. Scroll down to "Choose default apps by file type" and choose TextForge next to `.txt`.

You can also right-click a file, then Open with > Choose another app > TextForge, and tick "Always use this app".

On the command line, `textforge --register` and `textforge --unregister` add and remove the entries of the current user. They are below `HKEY_CURRENT_USER\Software`, no other user is affected.

## Linux

The packages install a desktop entry with the MIME types, so TextForge appears under "Open with" at once. For the plain program, use Settings > System > Open with > Add, or `textforge --register`.

To make it the default for the current user, use Settings > System > Default program for text files > Choose, or:

```sh
xdg-mime default io.github.ztxkk.TextForge.desktop text/plain
xdg-mime query default text/plain
```

Terminal programs such as `git` use the variable `EDITOR`. TextForge hands files over to a window that is already open and returns at once, so it is not suited for that.

## File types

`.txt` `.md` `.markdown` `.log` `.csv` `.tsv` `.ini` `.cfg` `.conf` `.toml` `.yaml` `.yml` `.json` `.xml` `.html` `.css` `.sql`

Other files open as well, for example by dropping them on the window.
