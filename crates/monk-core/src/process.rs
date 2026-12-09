//! Starting helper programs (`relate`, `git`, `ant`) quietly.

use std::process::Command;

/// On Windows, start `cmd` without a console window. The release
/// `monk-app.exe` has no console of its own, so every console program it
/// starts would otherwise open a window (and closing the one `relate serve`
/// got would stop the graph server). Only for programs whose output is
/// captured or discarded. Elsewhere it does nothing.
pub fn no_console(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
