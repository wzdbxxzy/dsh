// GUI 进程，不创建控制台窗口（debug 和 release 都一样）
#![windows_subsystem = "windows"]

fn main() {
    gsh_lib::run()
}
