# 6. AjFS, the file system

Files: `kernel/src/fs/`, `tools/mkimage/src/ajfs.rs`

## On-disk format

AjFS starts at LBA 2048 and uses 1 KiB blocks.

| Block | Contents |
|---|---|
| 0 | superblock: magic `AFJS`, version 3, block count, inode count |
| 1 | inode bitmap, one bit per inode |
| 2-3 | block bitmap, one bit per block (enough for 16 MiB) |
| 4-67 | inode table: 1024 inodes of 64 bytes |
| 68-132 | journal: a header block and 64 slots |
| 133.. | file and directory data |

An inode is 64 bytes: kind (file or directory), link count, size, modification time, **11 direct block numbers, one indirect block and one double indirect block**. The indirect block holds 256 more block numbers; the double indirect block holds 256 indirect blocks, for up to 11 KiB + 256 KiB + 64 MiB. The kernel caps files at 8 MiB because it reads a whole file into memory at once. Inode 1 is the root directory.

A directory's data is an array of 32-byte entries: a 4-byte inode number (0 means the slot is free) and a 28-byte name. Deleting a file zeroes its entry, and new entries reuse free slots.

The same format is written by `tools/mkimage` on the host, which copies `rootfs/` (and these notes, into `/docs`) onto the disk at build time.

## Operations

All calls take absolute paths (`fs::path::resolve` joins and normalises `.` and `..` against the shell's working directory):

- `read`, `write` (create or replace), `append`, `mkdir`, `list`, `remove` (file or empty directory), `rename` (also moves between directories), `exists`, `is_dir`, `usage`.
- `write` frees the old blocks and writes the new data into freshly allocated ones. It is simple and correct for the small files this OS handles; a large file edited in place would want block reuse.
- `rename` refuses to move a directory into itself.

## Durability and caching

**Every change goes straight to the disk** (write-through), followed by an ATA cache flush. In the browser the disk is a buffer that the page saves to IndexedDB shortly after each write, so closing the tab right after saving loses nothing. A 64-entry LRU cache of blocks serves repeated reads, which matters because walking a path reads every directory along it.

There is no journal. A crash halfway through a multi-block update can leave a block marked used but unreferenced; it cannot corrupt other files, because blocks are only reused after their bitmap bit is cleared.

## Concurrency

The whole file system sits behind one `Mutex`. Waiters yield instead of spinning, so a task saving a file does not freeze the desktop.

## /proc

`/proc` is not on the disk. The file calls check for paths under it first and hand them to `kernel/src/fs/proc.rs`, which makes each file from the kernel's state at the moment it is read: `meminfo` from the frame allocator, `uptime` from the timer, `cpuinfo` from CPUID, and a directory per task with a `status` file (name, state, CPU time, and how much user memory it has mapped). `self` is the task that is reading. Writes, renames and deletes there fail. Because it sits behind the same calls as AjFS, every program can use it without knowing: `cat /proc/meminfo` works in the kernel shell, in `sh` and from a user program's `open`. The user program `top` is built only on it, as `ps` is on Linux: it lists `/proc` with `readdir`, reads each task's `status`, and turns two samples a second apart into CPU percentages. A user process also has `/proc/<pid>/maps`, its memory map as on Linux: the program, the heap, each file mapped with `mmap`, any shared memory and the stack.

## Questions to expect

- *Why bitmaps instead of a free list?* Fixed size, trivially checked, and a whole bitmap fits in one or two blocks.
- *How would you support bigger files?* The double indirect block already allows 64 MiB; beyond that a triple indirect block, or extents (start, length pairs), which also make large sequential files cheaper to describe.
- *What would `fsck` check?* That every block referenced by an inode is marked used, every used block is referenced exactly once, and every directory entry points at a live inode.
- *Why put kernel information in files?* So every tool that reads files can read it, with no new system call per fact. Linux does the same with `/proc` and `/sys`.

## fsck

A create in AjFS is several disk writes: set a bit in the inode bitmap,
set bits in the block bitmap, write the data, write the inode, then add
the directory entry. Each one goes straight to the disk, so a reset in
the middle leaves the disk in a state no single write would. The usual
result is a leak: a bit says used, but nothing in the tree points there.

`fsck` walks the tree from the root, marking every inode it reaches and
every block those inodes point to (data blocks and the indirect tables),
then compares the result with the two bitmaps bit by bit. It reports
leaks, the worse case of a block in use but marked free (the next write
would hand it out a second time), blocks claimed twice, and directory
entries that point to an empty inode. `fsck -f` rewrites the bitmaps from
the walk.

`fsck --half-create` does the first two writes of a create and stops, so
the problem can be shown on demand:

    $ fsck --half-create
    took inode 54 and block 1014, then stopped as if the power went
    $ fsck
    fsck: 45 files, 8 directories, 1014 blocks in use
      1 inode marked used but unreachable (leaked)
      1 block marked used but unreachable (leaked)
    run fsck -f to rewrite the bitmaps from the tree

Since version 3 the journal below stops a reset from doing this, so
`--half-create` goes round the journal on purpose: it takes the bits as a
complete call of its own and stops there.

## Journal

Every public file system call is one transaction. While it runs, blocks
it changes in the metadata (superblock, bitmaps, inode table) and in
existing data blocks are held in memory. Blocks it allocates are written
straight away: nothing on disk points to them until the transaction
commits, so writing them early is safe. ext3 calls this ordered mode,
and it keeps a large file out of the journal, since only the bitmap and
inode blocks are logged.

When the call succeeds, commit:

1. copies each held block into a journal slot,
2. writes the header with a magic number, the count and where each block
   belongs. That one write is the commit point,
3. writes each block to its real place,
4. clears the header.

At mount, a header with the magic number means a reset came between 2
and 4, so the mount does step 3 again and clears it. Copying a block a
second time gives the same result, so a replay that is itself cut off can
run again. If the call fails part way, the held blocks are dropped and
the disk is as it was.

Blocks freed in a transaction are only released at commit. Otherwise the
same call could hand a freed block out again and overwrite it, while the
old inode on disk still points to it.

`fsck --crash-test` shows it working: it writes `journal-test.txt` and
resets the machine right after the commit point. The next boot prints
`fs: replayed 4 blocks from the journal`, the file is there, and `fsck`
is clean. CI runs the same test.

Version 2 disks, which have no journal, still mount, without journaling.

Question: why not journal the file data too? It would double every
write and an 8 MiB file wouldn't fit in 64 slots. Ordered mode gets the
property that matters: after a reset, nothing points to blocks that
weren't fully written.

Question: what if the reset comes while the header itself is being
written? The magic number, the count and all 64 targets fit in the first
512-byte sector of the header block, and disks write a sector all or
nothing, so the commit record lands whole or not at all. The replay also
skips any target past the end of the disk.
