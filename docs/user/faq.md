# FAQ

[Documentation](../README.md)

## What is RBXport for?

RBXport manages a rekordbox library and exports it to USB sticks and PRO DJ
LINK. It is not DJ performance software. See the [README](../../README.md) for
its scope.

## Can I register or map a DJ controller?

No. RBXport does not register DJ controllers, map their buttons, pads, or
knobs, and has no performance mode. This includes models such as the Pioneer
DDJ-FLX4, DDJ-FLX8, and DDJ-FLX10. A missing controller setup or performance
mode is not a bug in RBXport.

To set up a controller or use its performance mode, use rekordbox or the
controller's own software.

## Can I manage my library in RBXport and use it in rekordbox performance mode?

Yes, one after the other. RBXport has no library of its own: it opens the
library rekordbox is set to use (the `master.db` and `share` folder named by
`masterDbDirectory` in rekordbox's settings), so rekordbox opens the same
library without any conversion or setup. RBXport still has no performance mode.
Open rekordbox to use its performance mode and mixer.

Use them one at a time. RBXport refuses to change the library while rekordbox
or its agent is running, so quit rekordbox before editing in RBXport, then
quit RBXport before reopening rekordbox. Restoring a backup and syncing a USB
stick also need rekordbox closed; creating a backup does not.

Hot cue and beat grid edits on collection tracks save directly to the library.
To see those edits in rekordbox, open that same library. If the library is on
an external drive, keep it mounted while using either app. To copy playlists
to a USB device, use **SYNC** in Sync Manager.
[USB export guide](usb-export.md#what-a-selection-exports)

To use a different library in both apps, switch it in RBXport under
Preferences → Advanced → Database → Database management, or in rekordbox under
Preferences → Advanced. Either one sets the location the other reads. See
[Library location](../reference/library-location.md).

## Can I remove a track and delete its file from the disk?

Yes. Right-click a track, or a selection of tracks, and choose **Remove from
Collection and Delete File**, the entry below **Remove from Collection**.
RBXport asks you to confirm, then removes the tracks from the collection and
from every playlist and deletes their audio files from the disk. The files are
deleted permanently: they do not go to the Recycle Bin or Trash and cannot be
brought back, and the removal cannot be undone. If another track in the
collection uses the same file as a track you remove, that track is removed
from the collection too, and the confirmation says how many such tracks there
are. Folders are never deleted, so a folder that ends up
empty stays, as do the tracks' analysis files. Afterwards RBXport tells you
how many tracks it removed, how many files it deleted, and which files it
could not delete, for example because another program has the file open or
the file was already gone. The number of tracks can be higher than your
selection; RBXport says so when it also removed a track you had not selected.
There is no keyboard shortcut for it: the Delete key keeps running the removal
that leaves the files in place.

To find duplicate tracks and delete the lesser copies with their files, see
[All Duplicates](all-duplicates.md).

## How do I find missing tracks after moving my music?

Reconnect the drive and open **File → Display All Missing Files**. If the
folders moved together, select the affected tracks, click **Relocate**, and
pick the first file. Choose **Yes** to look for the others in the new
location. To search a whole drive by filename, add its music folder in
**Preferences → Advanced → Database → Auto Relocate Search Folders**,
then run **Auto Relocate**. See [Find missing tracks](missing-files.md).

## Do I need rekordbox to use RBXport on Linux?

No. On first start with no library, RBXport offers to create an empty one, and
you can import music, build playlists and export to a USB stick without
rekordbox or a copied `master.db`. See [Using RBXport on Linux](linux.md).

## On macOS, a track will not play and says "Operation not permitted"

That message means macOS refused RBXport permission to read the audio file.
RBXport is not sandboxed and only opens the file for reading, so the refusal
comes from macOS file privacy, not from the file's format or from rekordbox.

Try these in order, and stop at the first that works:

1. Open **System Settings → Privacy & Security → Files & Folders**, find
   RBXport, and turn on the folder or drive the track is in (for example
   Desktop, Documents, Downloads, a removable drive or a network volume).
   macOS asks the first time RBXport reads a protected location; if you
   chose Don't Allow, change it here.
2. If RBXport is not listed or the track is somewhere else (for example under
   `~/Music`), open **Privacy & Security → Full Disk Access**, turn RBXport
   on, and restart RBXport.
3. Check that your account can read the file in Finder (Get Info → Sharing &
   Permissions).

What is verified: a user on macOS reported that local tracks under `~/Music`
played with Full Disk Access on and failed with it off, and a read-only open
that the system refuses reports exactly this error. Which specific privacy
rule covers a given folder is decided by macOS and varies by version and
location; RBXport's own testing did not identify the rule for `~/Music`.
Full Disk Access is the broadest setting, so prefer step 1 where it works.
