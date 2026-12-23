cian — building from source on an offline Windows machine
=========================================================

This package is the whole of cian: the source, and every crate it depends
on, already downloaded. Nothing in a build of it reaches the network.

It is the package to bring in-house when the point is to change cian, not
just to run it. To only run it, take cian-src-win.zip (20 MB) and the engine
(4 MB) from the releases page instead, and build it there with
`node gui\pack.js`: one command, no Rust and no npm install.


What has to be on the machine first
-----------------------------------

That depends on which half you mean to change, and the two are very
different sizes.

**To work on the Electron front end, nothing.** Not Rust, not npm.
The front end is JavaScript; it talks to a prebuilt cian-server.exe over
a pipe. Take that one file (`cian-server-win-x64.exe.zip`, 4 MB, on the
releases page) and a standalone Electron. After an edit, restart Electron
to see it. See "The Electron front end" below.

Approximate sizes, to decide what to carry in:

    cian-server-win-x64.exe.zip   4 MB   the engine, one file
    cian-src-win.zip             20 MB   everything else, vim included;
                                         pack.js builds cian.exe from it
    cian-tui-win-x64.exe.zip      6 MB   the terminal build, one file

    gui\ + gui\vendor\           29 MB   the front end's own files
    Electron itself             247 MB   unzipped; ~100 MB as its own zip
    cian-win-x64.zip            123 MB   what pack.js makes: Electron
                                         included, double-click cian.exe
                                         (307 MB once unzipped)

**There are two ways to run the Electron front end, and the difference is
where Electron comes from.** What `pack.js --zip` makes includes it: one
folder with `cian.exe` in it. Hand that to people who only want to run
cian. Running `run.bat` from `gui\` needs an Electron already on the
machine, which suits the machine that builds. The releases page does not
carry the packed `cian-win-x64.zip`; make it on this machine.

**To change the Rust side**, install the four things below. If you are not
changing it, you need none of them: every release carries the engine
prebuilt in `cian-server-win-x64.exe.zip`. Unzip it and pass the file to
`gui\pack.js --engine <that file>`; pack.js copies it under the name the
front end looks for.

  Both cian-server.exe (the engine) and cian-tui.exe (the terminal build)
  compile C, because both carry Lua and SFTP. The list is the same for
  either one:

  1. Rust, MSVC flavour
       rust-<version>-x86_64-pc-windows-msvc.msi  (about 290 MB)
       https://forge.rust-lang.org/infra/other-installation-methods.html
       Take the standalone .msi. rustup-init.exe needs the network.
       BUILT-WITH.txt records the version this package was made with.
  2. Visual Studio Build Tools, for the C/C++ compiler (several GB).
       Offline layout:
          vs_BuildTools.exe --layout C:\vslayout ^
            --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended ^
            --lang en-US ja-JP
       Run that where there is network, carry C:\vslayout across.
  3. CMake            https://cmake.org/download/  (the .msi)
  4. NASM             https://www.nasm.us/          (the .exe installer)

       3 and 4 are for aws-lc-sys, the cryptography behind SFTP. It is
       the one dependency that builds a C library through CMake, and on
       x86_64 Windows its assembly goes through NASM. Both must be on
       PATH — open a new terminal after installing and check:
          cmake --version
          nasm -v

       If a build fails somewhere inside aws-lc-sys, check these two
       first.


Building
--------

Open "x64 Native Tools Command Prompt for VS", which has the MSVC
environment already set, and cd into this folder.

For the engine alone:

    cargo build --release --offline -p cian-server

For everything:

    cargo build --release --offline

Always pass --offline. With it, cargo uses the crates in vendor\ and
stops with an error if one is missing, instead of trying to reach
crates.io.

What lands in target\release\ :

    cian-tui.exe     the terminal build
    cian-server.exe  the engine the Electron front end talks to

Running the tests:

    cargo test --workspace --offline


The Electron front end
----------------------

`gui\` is a second front end that draws through Chromium instead of the
terminal. It is what this package is usually brought in-house for.

**It still needs no npm.** What it loads beyond Node's own modules — the
editor, the diagram drawer, the font — is already unpacked in `gui\vendor\`
in this package, which is the whole reason that folder is here. Nothing in
running it reaches the registry or the network.

What you have to supply is Electron itself:

    electron-v33.4.11-win32-x64.zip
    https://github.com/electron/electron/releases

Unzip that anywhere. Unzip cian-server-win-x64.exe.zip, rename the file
inside to cian-server.exe, and put it in gui\, next to run.bat (an engine
you built in target\ is found without copying). Then double-click:

    gui\run.bat

It looks for Electron in this order: %CIAN_ELECTRON%, the path written in
gui\electron.txt, an electron-v* folder in gui\ or up to two levels above
it, and gui\node_modules. When it finds none, it lists the places it
looked. When the engine is missing, it says so and stops.

To point it somewhere specific:

    set CIAN_ELECTRON=C:\path\to\electron-v33.4.11-win32-x64\electron.exe

The long way still works, and is what run.bat does:

    <where you unzipped>\electron.exe <this folder>\gui

No `npm install`, which would reach the network, and no `npm start`, which
would want node_modules to exist.

The engine is found automatically: gui\engine.js looks beside itself first,
then in target\release\ and target\debug\. When both of those exist, **the
newer file is used**, not always the release one. An engine copied into
gui\ comes before either, so delete it when you want to run your own build.

Editing gui\*.js or index.html and restarting Electron is the whole
development loop. Nothing is compiled.


Building the bundled cian.exe, by hand, on this machine
-------------------------------------------------------

This puts Electron, the front end and the engine in one folder that starts
by double-clicking `cian.exe`. The releases page does not carry it built.
The command is the same whether the source came from this bundle or from
`cian-src-win.zip` (20 MB).

    node gui\pack.js --out dist --platform win32 ^
        --electron C:\electron-v33.4.11-win32-x64 ^
        --engine target\release\cian-server.exe ^
        --rcedit C:\tools\rcedit-x64.exe --zip

What each part is for, and what happens without it:

  --electron   The unzipped Electron distribution (the folder holding
               electron.exe). Omit it and the script looks where run.bat
               looks, and stops if it finds none.
  --engine     Defaults to target\release\ then target\debug\. The
               engine goes *inside* the package: a bundled build cannot
               reach back into target\.
  --rcedit     Burns cian.ico and the version strings into cian.exe. A PE
               resource cannot be written from Node, so without this the
               exe keeps Electron's icon in Explorer. Everything else
               still works, and the window and taskbar are cian's own.
               One file, about 1 MB:
               https://github.com/electron/rcedit/releases
  --zip        Wraps the folder as cian-win-x64.zip. Leave it off to look
               at dist\cian\ first.

**It checks what it made and stops if something is wrong**: Monaco, the
bundled font, the engine or vim\ missing, Electron's default app left in
place, or **a .lua file in resources\app**. A config file beside the engine
wins over the user's own, for *writing* as well as reading, so one stray
init.lua sends everybody's bookmarks to a folder they may not be able to
write. `:where` inside cian says where it reads and where it writes.

`--app-only` rebuilds just resources\app in a folder that is already
packed (about 38 MB, Electron untouched). Use it to update cian on the same
machine.

electron-builder is not used. It downloads while it builds, and leaves
incomplete output when the network drops. pack.js only copies files and
then checks them.


What is in gui\vendor\, and when you have to rebuild it
-------------------------------------------------------

    monaco\          The editor: what F3 opens files in.
    monaco-vim.js    The vim grammar over it.
    mermaid.js       Diagrams in the Markdown preview.
    fonts\cian.ttf   HackGen Console NF: Japanese, monospaced, with the
                     Nerd Font glyphs the listing draws its icons from.

**The font is required.** Without it the listing falls back to a font on the
machine, so columns may not line up and the icons come out as boxes.

None of this is committed to the repository, so a *checkout* has to build it
once, on a machine with a network:

    cd gui
    npm install --omit=dev --no-audit --no-fund
    node vendor.js

`vendor.js` copies out of node_modules and looks for the font in, in order:
$CIAN_FONT, vendor-font\cian.ttf (where the release workflow puts it), and
the usual system locations. When it finds none it lists every place it
looked and carries on. The window still runs, but columns do not line up,
and pack.js refuses to package it.

**In this package all of that is already done.** You only need it if you take
a fresh clone instead.


How the offline part works
--------------------------

    vendor\              Every crate, unpacked. About six hundred of them.
    .cargo\config.toml   Tells cargo to read vendor\ instead of crates.io,
                         and links the C runtime into the exe.

Both are already in place. Do not delete or overwrite .cargo\config.toml.
Without it cargo ignores vendor\ and tries the network, and the exe it
builds does not start on a Windows that lacks VCRUNTIME140.dll.


Changing cian
-------------

Editing the source and rebuilding needs nothing further: the crates are
all here.

Adding or upgrading a dependency does need the network, because the new
crate is not in vendor\. Do that on a machine that has one:

    (add the crate to Cargo.toml)
    cargo vendor --versioned-dirs vendor

and bring the whole folder back across. cargo prints a [source] section at
the end. It is already in .cargo\config.toml, so do not redirect the output
into that file: that would erase the setting for the C runtime.


Contents
--------

    Cargo.toml, Cargo.lock, crates\   The source.
    vendor\                            Its dependencies.
    .cargo\config.toml                 The redirect that makes them count.
    vendor-font\cian.ttf               The bundled font. Normally fetched
                                       during a build; carried here instead.
    vim\                               The vim that pack.js puts beside
                                       cian.exe, for `:vim`.
    gui\vendor\                        The editor, the diagram drawer and
                                       the same font, for the Electron front
                                       end. Normally built by
                                       `node gui/vendor.js` against
                                       node_modules; carried here instead.
    examples\init.lua                  A starter configuration.
    gui\run.bat                        Starts the Electron front end.
    BUILT-WITH.txt                     The compiler and commit this was
                                       vendored from.
    README.md / README.ja.md           The manual.
