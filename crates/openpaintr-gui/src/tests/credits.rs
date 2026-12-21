//! The About command opens the Credits window, whose names and licenses open in
//! the web browser.

use crate::credits::{license_page, packages};

use super::*;

/// The text drawn in a frame, with where it is.
fn texts(output: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
    fn collect(shape: &egui::Shape, found: &mut Vec<(String, egui::Pos2)>) {
        match shape {
            egui::Shape::Text(text) => {
                // Where the glyphs are: a wrapped line may begin further left.
                let center = text
                    .galley
                    .mesh_bounds
                    .translate(text.pos.to_vec2())
                    .center();
                found.push((text.galley.text().to_owned(), center));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut found);
    }
    found
}

#[test]
fn about_shows_the_credits_with_links_to_pages_and_licenses() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(32, 24)?);
    driver.step();
    assert!(
        texts(&driver.step())
            .iter()
            .any(|(text, _)| text == tr("help")),
        "no help menu"
    );
    driver.app.renderer = crate::renderer::ActiveRenderer {
        interface: "Vulkan",
        device: Some("Test card".into()),
    };
    let context = driver.ctx.clone();
    driver.app.execute_command(&context, Command::About);
    let mut output = driver.step();
    // Until the layout of the window settles.
    for _ in 0..30 {
        output = driver.step();
    }
    let shown = texts(&output);
    for expected in [
        tr("credits"),
        tr("credits-intro"),
        &i18n::format("credits-renderer", &[&"Vulkan · Test card"]),
        "egui and eframe",
        "JFLib",
        "MIT",
    ] {
        assert!(
            shown.iter().any(|(text, _)| text == expected),
            "{expected} missing from {shown:?}"
        );
    }
    // A click on a license asks the system to open its page.
    let at = shown
        .iter()
        .find(|(text, _)| text == "MIT")
        .expect("license")
        .1;
    driver.run(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(at)]);
    driver.step();
    let mut opened = Vec::new();
    for pressed in [true, false] {
        let output = driver.run(
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        opened.extend(output.platform_output.commands.into_iter().filter_map(
            |command| match command {
                egui::OutputCommand::OpenUrl(url) => Some(url.url),
                _ => None,
            },
        ));
    }
    assert_eq!(opened, [license_page("MIT")]);
    // The window blocks the editor and closes with Escape.
    assert!(driver.app.credits_open);
    driver.press_key(egui::Key::Escape);
    driver.step();
    assert!(!driver.app.credits_open);
    assert!(packages().count() > 100);
    Ok(())
}

/// The Help menu's links: each opens its `https` page in a new browser tab.
#[test]
fn help_menu_links_open_expected_https_urls() -> io::Result<()> {
    use crate::commands::{DOCUMENTATION_URL, PROJECT_PAGE_URL, REPORT_PROBLEM_URL};
    use crate::shortcuts::{Base, BindableAction};

    let mut driver = TestDriver::new(Document::new(32, 24)?);
    driver.step();
    let context = driver.ctx.clone();
    let links = [
        (Command::Documentation, DOCUMENTATION_URL),
        (Command::ReportProblem, REPORT_PROBLEM_URL),
        (Command::ProjectPage, PROJECT_PAGE_URL),
    ];
    for (command, expected) in links {
        assert!(expected.starts_with("https://"), "{expected}");
        driver.app.execute_command(&context, command);
        let output = driver.step();
        let opened: Vec<egui::OpenUrl> = output
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::OpenUrl(open) => Some(open.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(opened, [egui::OpenUrl::new_tab(expected)], "{command:?}");
    }

    // The Help menu shows every link beside About.
    let bar = driver.step();
    let help = *text_rects(&bar, tr("help"))
        .first()
        .unwrap_or_else(|| panic!("{} is not shown", tr("help")));
    driver.click(help.center(), PointerButton::Primary, egui::Modifiers::NONE);
    let menu = driver.step();
    for expected in [
        tr("documentation"),
        tr("report-problem"),
        tr("project-page"),
        tr("about"),
    ] {
        assert!(
            !text_rects(&menu, expected).is_empty(),
            "{expected} missing from the Help menu"
        );
    }

    // F1 runs the documentation in the default profiles of both references,
    // and no other action claims it there.
    fn claims_f1<A: BindableAction>(base: Base) -> Vec<A> {
        A::ALL
            .iter()
            .copied()
            .filter(|action| action.defaults(base).contains(&"F1"))
            .collect()
    }
    for base in [Base::PaintNet, Base::Adobe] {
        assert_eq!(claims_f1::<Command>(base), [Command::Documentation]);
        assert!(claims_f1::<MouseAction>(base).is_empty());
    }
    let shortcuts = Shortcuts::default();
    assert_eq!(shortcuts.hint(Command::Documentation), "F1");
    Ok(())
}
