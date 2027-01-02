//! The playback menu in the menu bar of the Mac, and the one of its icon in the Dock.

use std::cell::RefCell;
use std::ffi::c_char;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuItem,
};
use objc2_foundation::{NSObject, NSString};

use super::{chosen, tr, Entry, Line, Message, Repeat, Shown, STATE};

/// What an item does.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Act {
    /// The same as in the menu of the icon next to the clock.
    Tray(Entry),
    Repeat(Repeat),
    /// What this key does in the window.
    Key(&'static str),
    /// It opens the items inside.
    Opens,
}

#[derive(Debug, PartialEq)]
struct Item {
    act: Act,
    text: String,
    enabled: bool,
    checked: bool,
    inside: Vec<Item>,
}

impl Item {
    fn new(act: Act, text: &str, enabled: bool) -> Self {
        Self {
            act,
            text: text.into(),
            enabled,
            checked: false,
            inside: Vec::new(),
        }
    }
}

impl From<Line> for Item {
    fn from(line: Line) -> Self {
        Self {
            checked: line.checked == Some(true),
            ..Self::new(Act::Tray(line.entry), &line.text, line.enabled)
        }
    }
}

/// The groups of items. They are always the same, only what they show changes.
/// No item has a key of its own: the menu would take it from the text fields.
fn groups(shown: &Shown, dock: bool) -> Vec<Vec<Item>> {
    let mut tray: Vec<Line> = shown.menu();
    let mut take = |entry: Entry| -> Item {
        let at = tray.iter().position(|line| line.entry == entry);
        tray.remove(at.expect("an entry of the menu")).into()
    };
    let repeat = Item {
        inside: [Repeat::Off, Repeat::All, Repeat::One]
            .map(|repeat| Item {
                checked: repeat == shown.repeat,
                ..Item::new(Act::Repeat(repeat), repeat.label(), true)
            })
            .into(),
        ..Item::new(Act::Opens, tr("Repeat"), true)
    };
    let timer = Item {
        act: Act::Opens,
        inside: shown.timer().into_iter().map(Item::from).collect(),
        ..take(Entry::Timer)
    };
    let song = take(Entry::Song);
    let play = vec![
        take(Entry::TogglePlay),
        take(Entry::Next),
        take(Entry::Previous),
    ];
    let order = vec![take(Entry::Shuffle), repeat];
    let favourite = take(Entry::Favourite);
    if dock {
        return vec![vec![song], play, order, vec![favourite]];
    }
    let volume = vec![
        Item::new(Act::Key("+"), tr("Increase Volume"), true),
        Item::new(Act::Key("-"), tr("Decrease Volume"), true),
        Item::new(Act::Key("m"), tr("Mute"), true),
    ];
    vec![play, order, volume, vec![favourite, timer]]
}

fn perform(act: Act) {
    let message = match act {
        Act::Tray(entry) => return chosen(entry),
        Act::Repeat(repeat) => Message::SetRepeat(repeat),
        Act::Key(key) => Message::KeysPressed(vec![key.into()]),
        Act::Opens => return,
    };
    if let Some(input) = &STATE.lock().input {
        let _ = input.send(message);
    }
}

define_class!(
    /// Told by the system which item was chosen.
    // SAFETY: NSObject has no rules for its subclasses, and this one has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AppleMusicRustMenuTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(itemChosen:))]
        fn item_chosen(&self, item: &NSMenuItem) {
            // Nothing stays borrowed while the action runs.
            let act = MENUS.with_borrow(|menus| {
                let acts = &menus.as_ref()?.acts;
                acts.get(usize::try_from(item.tag()).ok()?).copied()
            });
            if let Some(act) = act {
                perform(act);
            }
        }
    }
);

struct Menus {
    target: Retained<Target>,
    title: Retained<NSMenu>,
    dock: Retained<NSMenu>,
    /// The items of both menus, and what each one does, by its tag.
    items: Vec<Retained<NSMenuItem>>,
    acts: Vec<Act>,
}

thread_local! {
    static MENUS: RefCell<Option<Menus>> = const { RefCell::new(None) };
}

/// Calls `each` with every item, those inside another one right after it.
fn walk<'a>(items: &'a [Item], each: &mut impl FnMut(&'a Item)) {
    for item in items {
        each(item);
        walk(&item.inside, each);
    }
}

impl Menus {
    fn new(main: MainThreadMarker, shown: &Shown) -> Self {
        // SAFETY: the init of NSObject.
        let target = unsafe { msg_send![Target::alloc(main), init] };
        let mut menus = Self {
            target,
            title: NSMenu::new(main),
            dock: NSMenu::new(main),
            items: Vec::new(),
            acts: Vec::new(),
        };
        for (menu, dock) in [(menus.title.clone(), false), (menus.dock.clone(), true)] {
            menu.setAutoenablesItems(false);
            for (index, group) in groups(shown, dock).iter().enumerate() {
                if index > 0 {
                    menu.addItem(&NSMenuItem::separatorItem(main));
                }
                menus.add(main, &menu, group);
            }
        }
        menus
    }

    fn add(&mut self, main: MainThreadMarker, menu: &NSMenu, items: &[Item]) {
        for item in items {
            let native = NSMenuItem::new(main);
            native.setTag(self.acts.len() as isize);
            self.acts.push(item.act);
            self.items.push(native.clone());
            if item.inside.is_empty() {
                // SAFETY: the target has this method, and is kept with the menus.
                unsafe {
                    native.setTarget(Some(&self.target));
                    native.setAction(Some(sel!(itemChosen:)));
                }
            } else {
                let inside = NSMenu::new(main);
                inside.setAutoenablesItems(false);
                self.add(main, &inside, &item.inside);
                native.setSubmenu(Some(&inside));
            }
            menu.addItem(&native);
        }
    }

    fn follow(&self, shown: &Shown) {
        self.title.setTitle(&NSString::from_str(tr("Playback")));
        let mut natives = self.items.iter();
        for group in [false, true].iter().flat_map(|dock| groups(shown, *dock)) {
            walk(&group, &mut |item| {
                let Some(native) = natives.next() else {
                    return;
                };
                native.setTitle(&NSString::from_str(&item.text));
                native.setEnabled(item.enabled);
                native.setState(if item.checked {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            });
        }
    }
}

/// The system asks the delegate of the app for the menu of the Dock.
extern "C-unwind" fn dock_menu(_: &AnyObject, _: Sel, _: &AnyObject) -> *const NSMenu {
    MENUS.with_borrow(|menus| {
        menus
            .as_ref()
            .map_or(std::ptr::null(), |menus| Retained::as_ptr(&menus.dock))
    })
}

/// Teaches the delegate of the window library to answer with [`dock_menu`].
fn answer_the_dock(app: &NSApplication) {
    let Some(delegate) = app.delegate() else {
        return;
    };
    let object: &AnyObject = (*delegate).as_ref();
    let class: *const AnyClass = object.class();
    // SAFETY: the function takes and returns what these types say, an object and a
    // selector for an object, and a method already there is left alone.
    unsafe {
        let method: Imp = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> *const NSMenu,
            Imp,
        >(dock_menu);
        let types: *const c_char = c"@@:@".as_ptr();
        objc2::ffi::class_addMethod(class.cast_mut(), sel!(applicationDockMenu:), method, types);
    }
}

/// Adds the menus the first time, then keeps them up to date. Only from the thread
/// of the window.
pub fn apply(shown: &Shown) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    if MENUS.with_borrow(Option::is_none) {
        // Made by the window library when the app starts.
        let Some(bar) = app.mainMenu() else {
            return;
        };
        let menus = Menus::new(main, shown);
        let holder = NSMenuItem::new(main);
        holder.setSubmenu(Some(&menus.title));
        bar.addItem(&holder);
        MENUS.set(Some(menus));
        answer_the_dock(&app);
    }
    MENUS.with_borrow(|menus| {
        if let Some(menus) = menus {
            menus.follow(shown);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(shown: &Shown, dock: bool) -> Vec<String> {
        let mut texts = Vec::new();
        for group in groups(shown, dock) {
            walk(&group, &mut |item| texts.push(item.text.clone()));
        }
        texts
    }

    fn playing() -> Shown {
        Shown {
            song: Some(crate::glass::preview_tests::track(1)),
            keeps: true,
            playing: true,
            shuffle: true,
            repeat: Repeat::One,
            ..Shown::default()
        }
    }

    #[test]
    fn the_menus_have_the_same_items_whatever_plays() {
        for dock in [false, true] {
            let acts = |shown: &Shown| {
                let mut acts = Vec::new();
                for group in groups(shown, dock) {
                    walk(&group, &mut |item| acts.push(item.act));
                }
                acts
            };
            assert_eq!(acts(&Shown::default()), acts(&playing()));
        }
    }

    #[test]
    fn the_menus_show_what_plays() {
        crate::lang::tests::only_here("en-GB");
        assert_eq!(texts(&Shown::default(), false)[0], "Play");
        assert_eq!(texts(&playing(), false)[0], "Pause");
        assert_eq!(texts(&playing(), true)[1], "Pause");
        let order = &groups(&playing(), true)[2];
        assert!(order[0].checked);
        let marks: Vec<_> = order[1].inside.iter().map(|item| item.checked).collect();
        assert_eq!(marks, [false, false, true]);
    }
}
