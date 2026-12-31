use super::{Action, Glyph, Item, Menu, Row, Then, count_label, mark};
use async_channel::Sender;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, available, define_class, msg_send,
    rc::Retained, runtime::ProtocolObject, sel,
};
use objc2_app_kit::{
    NSBitmapImageRep, NSCellImagePosition, NSEventModifierFlags, NSFont, NSImage, NSMenu,
    NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem,
};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSSize, NSString};
use std::cell::RefCell;

/// The icon's canvas. The tile in it is 16 points, like its neighbours.
const ICON: f64 = 18.;
/// AppKit sets a title close to its image. Two points more keep the 1 in the
/// tile apart from a count of 1.
const COUNT_GAP: f64 = 2.;

struct Dispatch {
    tx: Sender<Action>,
    action: Action,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "PuppyOneStatusAction"]
    #[ivars = Dispatch]
    struct Target;
    unsafe impl NSObjectProtocol for Target {}
    impl Target {
        #[unsafe(method(selectItem:))]
        fn select(&self, _: &NSMenuItem) {
            let _ = self.ivars().tx.try_send(self.ivars().action.clone());
        }
    }
);

struct Contents {
    tx: Sender<Action>,
    rows: RefCell<Vec<Row>>,
    // AppKit menu targets are weak.
    targets: RefCell<Vec<Retained<Target>>>,
}

define_class!(
    // Agents change state while the user reads the menu. Rows are built when it
    // opens, so an open one keeps its rows and their targets until it closes.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "PuppyOneStatusMenu"]
    #[ivars = Contents]
    struct Owner;
    unsafe impl NSObjectProtocol for Owner {}
    unsafe impl NSMenuDelegate for Owner {
        #[unsafe(method(menuNeedsUpdate:))]
        fn needs_update(&self, menu: &NSMenu) {
            menu.removeAllItems();
            let mut targets = vec![];
            self.fill(menu, &self.ivars().rows.borrow(), &mut targets);
            self.ivars().targets.replace(targets);
        }
    }
);

impl Owner {
    fn new(tx: Sender<Action>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Contents {
            tx,
            rows: RefCell::default(),
            targets: RefCell::default(),
        });
        // SAFETY: NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn fill(&self, menu: &NSMenu, rows: &[Row], targets: &mut Vec<Retained<Target>>) {
        let mtm = self.mtm();
        menu.setAutoenablesItems(false);
        for row in rows {
            if matches!(row, Row::Heading(_))
                && menu.numberOfItems() > 0
                && !available!(macos = 14.0)
            {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
            let native = match row {
                Row::Separator => NSMenuItem::separatorItem(mtm),
                Row::Heading(text) => heading(text, mtm),
                Row::Item(item) => self.item(item, targets),
            };
            menu.addItem(&native);
        }
    }

    fn item(&self, item: &Item, targets: &mut Vec<Retained<Target>>) -> Retained<NSMenuItem> {
        let mtm = self.mtm();
        let native = NSMenuItem::new(mtm);
        native.setTitle(&NSString::from_str(&item.title));
        if let Some(detail) = &item.detail
            && available!(macos = 14.4)
        {
            native.setSubtitle(Some(&NSString::from_str(detail)));
        }
        native.setImage(item.glyph.as_ref().and_then(picture).as_deref());
        if let Some(key) = item.key {
            native.setKeyEquivalent(&NSString::from_str(key));
        }
        if item.alternate {
            native.setKeyEquivalentModifierMask(
                NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            );
            native.setAlternate(true);
        }
        match &item.then {
            Then::Nothing => native.setEnabled(false),
            Then::Open(rows) => {
                let submenu = NSMenu::new(mtm);
                self.fill(&submenu, rows, targets);
                native.setSubmenu(Some(&submenu));
            }
            Then::Do(action) => {
                let target = Target::alloc(mtm).set_ivars(Dispatch {
                    tx: self.ivars().tx.clone(),
                    action: action.clone(),
                });
                // SAFETY: NSObject initializer and a matching one-argument
                // target selector. `targets` lives as long as the open menu.
                unsafe {
                    let target: Retained<Target> = msg_send![super(target), init];
                    native.setTarget(Some(&target));
                    native.setAction(Some(sel!(selectItem:)));
                    targets.push(target);
                }
            }
        }
        native
    }
}

fn heading(text: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let text = NSString::from_str(text);
    if available!(macos = 14.0) {
        return NSMenuItem::sectionHeaderWithTitle(&text, mtm);
    }
    let item = NSMenuItem::new(mtm);
    item.setTitle(&text);
    item.setEnabled(false);
    item
}

fn picture(glyph: &Glyph) -> Option<Retained<NSImage>> {
    match glyph {
        Glyph::Symbol(name) => NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(name),
            None,
        ),
        Glyph::Picture { png, ink } => {
            let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png))?;
            image.setSize(NSSize::new(16., 16.));
            image.setTemplate(*ink);
            Some(image)
        }
    }
}

/// The tile, one bitmap per display scale so its edges stay on whole pixels.
fn icon(gap: f64) -> Option<Retained<NSImage>> {
    let size = NSSize::new(ICON + gap, ICON);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    for scale in [1., 2.] {
        let (width, height) = ((size.width * scale) as u32, (size.height * scale) as u32);
        let png = mark::draw(mark::TEMPLATE, width, height)?.encode_png().ok()?;
        let bitmap = NSBitmapImageRep::initWithData(
            NSBitmapImageRep::alloc(),
            &NSData::with_bytes(&png),
        )?;
        bitmap.setSize(size);
        image.addRepresentation(&bitmap);
    }
    image.setTemplate(true);
    image.setAccessibilityDescription(Some(&NSString::from_str("PuppyOne")));
    Some(image)
}

pub struct Tray {
    item: Retained<NSStatusItem>,
    owner: Retained<Owner>,
    /// The count and dimming on screen.
    shown: Option<(String, bool)>,
    mtm: MainThreadMarker,
}

impl Tray {
    pub fn install(menu: &Menu, tx: Sender<Action>) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let owner = Owner::new(tx, mtm);
        let native = NSMenu::new(mtm);
        native.setDelegate(Some(ProtocolObject::from_ref(&*owner)));
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.);
        item.setMenu(Some(&native));
        let mut tray = Self {
            item,
            owner,
            shown: None,
            mtm,
        };
        tray.update(menu);
        tray.shown.is_some().then_some(tray)
    }

    pub fn update(&mut self, menu: &Menu) {
        self.owner.ivars().rows.replace(menu.rows.clone());
        let Some(button) = self.item.button(self.mtm) else {
            return;
        };
        button.setToolTip(Some(&NSString::from_str(&menu.tooltip)));
        let next = (count_label(menu.count), menu.away);
        if self.shown.as_ref() == Some(&next) {
            return;
        }
        let counted = !next.0.is_empty();
        let Some(image) = icon(if counted { COUNT_GAP } else { 0. }) else {
            return;
        };
        button.setImage(Some(&image));
        button.setImagePosition(if counted {
            NSCellImagePosition::ImageLeading
        } else {
            NSCellImagePosition::ImageOnly
        });
        button.setFont(Some(&NSFont::menuBarFontOfSize(0.)));
        button.setTitle(&NSString::from_str(&next.0));
        button.setAppearsDisabled(menu.away);
        self.shown = Some(next);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.item.setMenu(None);
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
