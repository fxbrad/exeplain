<p align="center">
  <img src="assets/banner.svg" alt="Exeplain. Know what a file does before you open it." width="100%">
</p>

<p align="center">
  <img src="assets/badge-status.svg" alt="Status: early design">
  <img src="assets/badge-platform.svg" alt="Made for Windows 11">
  <img src="assets/badge-language.svg" alt="Built in Rust">
</p>

<p align="center">
  <a href="#how-it-looks">How it looks</a> ·
  <a href="#the-four-answers">The four answers</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#your-files-stay-yours">Privacy</a> ·
  <a href="#free-and-paid">Free and paid</a> ·
  <a href="#roadmap">Roadmap</a> ·
  <a href="#build-it-yourself">Build it</a> ·
  <a href="#questions">Questions</a>
</p>

**Know what a file does before you open it.** Exeplain lives inside File Explorer on Windows 11. Point at a file and a small popup tells you whether it looks safe. Ask why, and it explains what the file does in plain words.

> [!IMPORTANT]
> Exeplain is at an early stage. The popup, the right-click item, the quick checks and a small AI that runs on your PC work, but there is no release to download yet, and this page describes the whole plan.

## How it looks

<p align="center">
  <img src="assets/hover.svg" alt="Design preview: pointing at files in File Explorer shows a small popup saying whether each one looks safe" width="100%">
</p>

<p align="center"><sub>Design preview with made-up files and answers.</sub></p>

No dashboard to manage, no alerts sliding in from the corner, and no adverts. The answer sits next to the file you are already looking at.

## The four answers

| | Exeplain says | What it means |
| :---: | :--- | :--- |
| <img src="assets/safe.svg" width="22" alt=""> | **We think it’s safe** | The file was recognised or read, and nothing harmful was found. |
| <img src="assets/unsafe.svg" width="22" alt=""> | **Not safe. Don’t open it** | The file is known to be harmful, or does something harmful. |
| <img src="assets/unsure.svg" width="22" alt=""> | **Not sure about this one** | Part of the file could not be read, so Exeplain won’t guess. |
| <img src="assets/unchecked.svg" width="22" alt=""> | **Not checked yet** | Nobody has looked at it. Press **Check it** to start. |

Every checked file has a **Why?** behind its answer. For example:

> It says it adds game skins, but it copies the passwords saved in your browser and sends them to a stranger.

## How it works

```mermaid
flowchart LR
    A[New file] --> B{Seen before?}
    B -- Yes --> F[Answer beside the file]
    B -- No --> C[Unpack it]
    C --> D[Read the code inside]
    D --> E[Check each claim<br>against the file]
    E --> F
```

1. **Recognise it.** A file that is already known gets its answer straight away.
2. **Unpack it.** Installers and archives are opened to see what they contain.
3. **Read it.** AI and reverse engineering tools work through the parts that matter: files, passwords, network and start-up. The file is never run.
4. **Check it.** A second step confirms that each claim matches something in the file.
5. **Answer.** One plain sentence first, with the detail behind **Why?**

<details>
<summary><b>What it is being built with</b></summary>

<br>

Exeplain is written in [Rust](https://www.rust-lang.org), which gives native speed and memory safety without a runtime to load. Both matter for code that runs inside File Explorer and opens files nobody trusts.

| Part | Job |
| :--- | :--- |
| **Explorer extension** | Adds “What does this do?” to the right-click menu and looks up saved answers. Kept tiny so File Explorer stays fast. |
| **Background app** | Watches for new downloads, shows the popup and remembers results. |
| **Engine** | Recognises, unpacks and reads files. |

</details>

## Your files stay yours

- **Quick checks send a fingerprint, not the file.** A fingerprint is a short code worked out from the file’s contents.
- **“Check it” reads the file on your PC.** The AI is a 397 MB download that Exeplain asks about first, and the file isn’t sent anywhere.
- **Uploads need your yes.** A file leaves your PC only when you ask for a deep read.
- **Pointing at a file never uploads it.**
- **Nothing is deleted behind your back.** Exeplain warns, and you decide.

## Free and paid

Everything that runs on your PC will be free and open source. A subscription will cover the servers that do deep reads for you.

| | Free | Paid |
| :--- | :---: | :---: |
| Popup and right-click menu | ✅ | ✅ |
| Quick checks for known files | ✅ | ✅ |
| Reports already made for the same file | ✅ | ✅ |
| Reads by the small AI on your PC | ✅ | ✅ |
| Deep reads by a larger AI | With your own AI | Done for you |

## Roadmap

- [x] Design the popup
- [ ] Test how well files can be read and explained
- [x] Prototype the popup in File Explorer
- [ ] First release for Windows 11
- [ ] Automatic checks beyond the Downloads folder

## Build it yourself

You need Windows 11, [Rust](https://rustup.rs), [CMake](https://cmake.org), [LLVM](https://llvm.org) and the C++ tools that Rust’s installer offers to add.

```powershell
git clone https://github.com/fxbrad/exeplain
cd exeplain
cargo run --release -- --here
```

That runs Exeplain without installing it. To install it for your Windows account, open `target\release\exeplain.exe` and choose **Install**. It appears under **Installed apps** in Windows Settings, where you can remove it again.

Exeplain sits beside the clock. Rest the pointer on a program or script in File Explorer to see the popup. For the full answer, right-click the file, pick **Show more options**, then **What does this do?** To stop Exeplain, right-click its icon and choose **Quit Exeplain**.

## Questions

<details>
<summary><b>Does it replace Microsoft Defender?</b></summary>

<br>

No. Exeplain is designed to run beside it. Defender blocks known threats, and Exeplain helps you decide about the file in front of you.

</details>

<details>
<summary><b>Can it be wrong?</b></summary>

<br>

Yes, as any antivirus can. When Exeplain can’t read a whole file it will say so instead of calling it safe.

</details>

<details>
<summary><b>Which files will it check?</b></summary>

<br>

Windows programs, installers and scripts to begin with. Office files and PDFs are not part of the first version.

</details>

<details>
<summary><b>Will it work on Mac or Linux?</b></summary>

<br>

Not for now. It is built around File Explorer on Windows 11.

</details>

## Licence

Exeplain is open source under the [GNU Affero General Public License v3.0](LICENSE). You can use, study, change and share it. If you release a changed version, or run one as an online service, you have to share your changes under the same licence.
