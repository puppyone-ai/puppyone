use super::{Action, Badge, Menu, Row, icon};
use async_channel::Sender;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, sel,
};
use objc2_app_kit::{NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSSize, NSString};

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
            let _ = self.ivars().tx.try_send(self.ivars().action);
        }
    }
);

pub struct Tray {
    item: Retained<NSStatusItem>,
    tx: Sender<Action>,
    // AppKit menu targets are weak.
    targets: Vec<Retained<Target>>,
    badge: Option<Badge>,
    mtm: MainThreadMarker,
}
impl Tray {
    pub fn install(menu: &Menu, tx: Sender<Action>) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.);
        let mut tray = Self {
            item,
            tx,
            mtm,
            targets: vec![],
            badge: None,
        };
        tray.update(menu);
        tray.badge.map(|_| tray)
    }

    pub fn update(&mut self, menu: &Menu) {
        let mtm = self.mtm;
        let Some(button) = self.item.button(mtm) else {
            return;
        };
        if self.badge != Some(menu.badge)
            && let Some(png) = icon(menu.badge)
            && let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&png))
        {
            image.setSize(NSSize::new(18., 18.));
            image.setTemplate(menu.badge == Badge::Idle);
            button.setImage(Some(&image));
            self.badge = Some(menu.badge);
        }
        button.setToolTip(Some(&NSString::from_str(&menu.tooltip)));
        let native = NSMenu::new(mtm);
        native.setAutoenablesItems(false);
        let mut targets = vec![];
        for row in &menu.rows {
            let item = match row {
                Row::Separator => NSMenuItem::separatorItem(mtm),
                Row::Label(text) => {
                    let item = NSMenuItem::new(mtm);
                    item.setTitle(&NSString::from_str(text));
                    item.setEnabled(false);
                    item
                }
                Row::Item(text, action, checked) => {
                    let allocated = Target::alloc(mtm).set_ivars(Dispatch {
                        tx: self.tx.clone(),
                        action: *action,
                    });
                    // SAFETY: NSObject initializer and a matching one-argument
                    // target selector. Keep each target alive with its menu.
                    let (target, item) = unsafe {
                        let target: Retained<Target> = msg_send![super(allocated), init];
                        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(text),
                            Some(sel!(selectItem:)),
                            &NSString::from_str(""),
                        );
                        item.setTarget(Some(&target));
                        (target, item)
                    };
                    item.setState(isize::from(*checked));
                    let symbol = match action {
                        Action::Open => Some("macwindow"),
                        Action::NewChat => Some("square.and.pencil"),
                        Action::Settings => Some("gearshape"),
                        Action::Pause(true) => Some("pause.circle"),
                        Action::Pause(false) => Some("play.circle"),
                        _ => None,
                    };
                    if let Some(symbol) = symbol
                        && let Some(image) =
                            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                                &NSString::from_str(symbol),
                                None,
                            )
                    {
                        item.setImage(Some(&image));
                    }
                    targets.push(target);
                    item
                }
            };
            native.addItem(&item);
        }
        self.item.setMenu(Some(&native));
        self.targets = targets;
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        self.item.setMenu(None);
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
