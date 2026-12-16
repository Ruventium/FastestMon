//! A short-lived CSV producer for Test-Panel.ps1. No ETW or hardware required.
use std::{env, thread, time::Duration};

fn main() {
    let dir = env::current_exe().unwrap().parent().unwrap().to_owned();
    for _ in 0..100 {
        if dir.join("emit.flag").exists() {
            println!("Application,MsBetweenPresents");
            for _ in 0..5 {
                for _ in 0..200 {
                    println!("fixture,8.25");
                }
                std::io::Write::flush(&mut std::io::stdout()).unwrap();
                thread::sleep(Duration::from_millis(250));
            }
            println!("fixture,32.0");
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}
