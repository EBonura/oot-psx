//! Controlled input backend for the ACTUAL production scene_bundle factory.
//! This checks factory rollback/publication, not CD DMA/poison-guard behavior.
use std::{cell::RefCell, path::Path};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    Input,
    Format,
}
struct Fixture {
    bytes: [&'static [u8]; 4],
    cursor: usize,
    reads: usize,
    fail_after: Option<usize>,
    releases: Vec<usize>,
}
thread_local! {static FIXTURE:RefCell<Option<Fixture>>=const {RefCell::new(None)};}
pub fn mark() -> usize {
    FIXTURE.with(|f| f.borrow().as_ref().unwrap().cursor)
}
pub fn release(mark: usize) {
    FIXTURE.with(|f| {
        let mut f = f.borrow_mut();
        let f = f.as_mut().unwrap();
        f.releases.push(mark);
        f.cursor = mark.min(f.cursor);
    });
}
pub fn load_result(id: u32) -> Result<&'static [u8], LoadError> {
    FIXTURE.with(|f| {
        let mut f = f.borrow_mut();
        let f = f.as_mut().unwrap();
        assert_eq!(id, 3 + f.reads as u32);
        let bytes = f.bytes[f.reads];
        f.reads += 1;
        f.cursor += (bytes.len() + 3) / 4;
        if f.fail_after == Some(f.reads) {
            Err(LoadError::Input)
        } else {
            Ok(bytes)
        }
    })
}
fn fixture(fail_after: Option<usize>, corrupt: Option<usize>) {
    let directory = std::env::var("OOT_SCENE_BUNDLE_INPUTS")
        .expect("receipt-bound canonical raw chunks directory");
    let bytes = core::array::from_fn(|index| {
        let mut bytes =
            std::fs::read(Path::new(&directory).join(format!("room_{}.psxc", index + 3))).unwrap();
        if corrupt == Some(index) {
            bytes[0] ^= 0xff;
        }
        let len = bytes.len();
        let mut words = vec![0u32; (len + 3) / 4];
        let aligned = unsafe {
            std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 4)
        };
        aligned[..len].copy_from_slice(&bytes);
        let words = Box::leak(words.into_boxed_slice());
        unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), len) }
    });
    FIXTURE.with(|f| {
        *f.borrow_mut() = Some(Fixture {
            bytes,
            cursor: 1000,
            reads: 0,
            fail_after,
            releases: Vec::new(),
        })
    });
}
#[test]
fn actual_factory_rolls_back_after_each_original_chunk() {
    for after in 1..=4 {
        fixture(Some(after), None);
        assert!(matches!(
            crate::scene_bundle::load_forest(),
            Err(LoadError::Input)
        ));
        FIXTURE.with(|f| {
            let f = f.borrow();
            let f = f.as_ref().unwrap();
            assert_eq!(f.cursor, 1000);
            assert_eq!(f.reads, after);
            assert_eq!(f.releases, [1000]);
        });
    }
}
#[test]
fn actual_factory_rejects_each_malformed_original_bank_without_publication() {
    for corrupt in 0..4 {
        fixture(None, Some(corrupt));
        assert!(matches!(
            crate::scene_bundle::load_forest(),
            Err(LoadError::Format)
        ));
        FIXTURE.with(|f| {
            let f = f.borrow();
            let f = f.as_ref().unwrap();
            assert_eq!(f.cursor, 1000);
            assert_eq!(f.reads, 4);
            assert_eq!(f.releases, [1000]);
        });
    }
}
#[test]
fn actual_factory_publishes_validated_bundle_and_scene_view_can_retire() {
    fixture(None, None);
    let bundle = crate::scene_bundle::load_forest().unwrap();
    assert_eq!(bundle.mark, 1000);
    assert!(bundle
        .rooms
        .iter()
        .all(|b| crate::prm::Prm::new(b).is_some()));
    assert!(crate::collision::Col::new(bundle.collision).is_some());
    let mut scene =
        crate::scene_bundle::ScenePrm::live(crate::prm::Prm::new(bundle.rooms[0]).unwrap());
    assert!(scene.is_live());
    scene.clear();
    assert!(!scene.is_live());
    FIXTURE.with(|f| {
        let f = f.borrow();
        let f = f.as_ref().unwrap();
        assert_eq!(f.reads, 4);
        assert!(f.releases.is_empty());
        assert!(f.cursor > 1000);
    });
}
