//! A representation no reader here reads is **said**, with its type, and what is not a shape stays out.
//!
//! `scene::of_package` used to skip every unsupported object without a line, so a package holding a
//! `RepresentationSetRepresentation` came back as complete: nothing in `refused`, nothing drawn, nothing said. A
//! CRS, a property or an interpretation is not a shape and must stay silent, or the one line that matters is buried
//! among hundreds.
//!
//! Built by hand, no file read.

use energyml_core::registry::DynObject;
use energyml_domain::source::{ArraySource, ObjectSource};
use energyml_geometry::scene::{self, Request};
use energyml_resqml_2_0_1::{LocalDepth3dCrs, RepresentationSetRepresentation};
use energyml_storage::ObjectSummary;

const SET: &str = "5e500000-0000-4000-8000-000000000001";
const CRS: &str = "c2500000-0000-4000-8000-000000000002";

struct Package;

impl ObjectSource for Package {
    fn object(&self, uuid: &str) -> Option<Box<dyn DynObject>> {
        match uuid {
            SET => Some(Box::new(RepresentationSetRepresentation {
                uuid: SET.to_string(),
                ..Default::default()
            })),
            CRS => Some(Box::new(LocalDepth3dCrs {
                uuid: CRS.to_string(),
                ..Default::default()
            })),
            _ => None,
        }
    }
}

impl ArraySource for Package {
    fn locate(&self, _object: &dyn energyml_core::value::Reflect) -> Vec<energyml_storage::ArrayLocation> {
        Vec::new()
    }
    fn metadata(
        &self,
        location: &energyml_storage::ArrayLocation,
    ) -> energyml_domain::Result<energyml_storage::ArrayMetadata> {
        Err(energyml_domain::Error::Missing(location.field_path.clone()))
    }
    fn read(
        &self,
        location: &energyml_storage::ArrayLocation,
    ) -> energyml_domain::Result<energyml_storage::ArrayData> {
        Err(energyml_domain::Error::Missing(location.field_path.clone()))
    }
    fn read_into(
        &self,
        location: &energyml_storage::ArrayLocation,
        _out: &mut energyml_storage::array::ArrayBuffer<'_>,
    ) -> energyml_domain::Result<energyml_storage::ArrayMetadata> {
        Err(energyml_domain::Error::Missing(location.field_path.clone()))
    }
}

/// The unsupported representation is a line of `refused` that names its uuid and its type; the CRS is not.
///
/// Break it: restore the bare `continue` in `scene::of_package` and `refused` is empty; drop the
/// `ends_with("Representation")` test and the CRS is listed too, so the length is 2.
#[test]
fn an_unsupported_representation_is_refused_with_its_type_and_a_crs_is_not() {
    let resources = vec![
        ObjectSummary::new(
            format!("eml:///resqml20.obj_RepresentationSetRepresentation({SET})"),
            SET,
            "resqml20.obj_RepresentationSetRepresentation",
        ),
        ObjectSummary::new(
            format!("eml:///resqml20.obj_LocalDepth3dCrs({CRS})"),
            CRS,
            "resqml20.obj_LocalDepth3dCrs",
        ),
    ];

    let read = scene::of_package(&resources, &Package, &Request::default());

    assert!(read.objects.is_empty());
    assert!(read.unreadable.is_empty(), "{:?}", read.unreadable);
    assert_eq!(read.refused.len(), 1, "{:?}", read.refused);
    let line = &read.refused[0];
    assert!(line.contains(SET), "{line}");
    assert!(line.contains("RepresentationSetRepresentation"), "{line}");
}
