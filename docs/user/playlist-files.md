# Playlist files

[Documentation](../README.md)

Bring in a playlist another app wrote, or write one that another app can
read. The formats are `.m3u8`, `.m3u` and `.pls`.

## Import

Do one of these:

- Right-click **Playlists** or a playlist folder and choose
  **Import playlist files (m3u, m3u8, pls)…**.
- Choose **File › Import playlist files (m3u, m3u8, pls)…**. The playlists go
  under **Playlists**.
- Drag the files from Explorer or Finder onto **Playlists** or a playlist
  folder.

Each file becomes one playlist, named after the file, with the tracks in the
file's order.

| In the file | What happens |
| --- | --- |
| A track the collection has | It is added to the playlist. |
| A track the collection does not have | It is imported into the collection first. The audio file stays where it is. |
| A track whose file is gone | It is skipped, and the status bar says how many were. |
| A web address, such as a radio stream | It is skipped. |
| The same track twice | It is in the playlist once. |

A file none of whose tracks can be found makes no playlist. When a list with
the same name is already there, **Preferences › Playlists** decides what
happens, as it does for a dropped folder.

An import is not in **Edit › Undo**. To reverse it, delete the playlist; the
imported tracks stay in the collection.

## Export

Right-click a playlist, open **Export a playlist to a file** and choose
`m3u8`, `m3u`, `pls` or `txt`.

| Format | Use it for |
| --- | --- |
| `m3u8` | Most music apps. The text is UTF-8, so every character survives. |
| `m3u` | Older apps. The text is Windows-1252, or UTF-8 when a name has a character that does not fit. |
| `pls` | Apps that read PLS. |
| `txt` | A list to read or print, as rekordbox writes it. It cannot be imported. |

The files hold full paths, so they work on this computer, or on another one
that has the music in the same place.
