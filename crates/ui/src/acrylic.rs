//! The acrylic of Windows 11: what is behind the window, blurred by the compositor, with the luminosity and the tint of
//! WinUI. Unlike the material of WinUI it stays on while the window is not active (the dock never is).

use crate::theme::Color;
use std::cell::RefCell;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::UI::Composition::{CompositionBrush, CompositionEffectSourceParameter, Compositor};
use windows::Win32::Foundation::{E_BOUNDS, E_INVALIDARG};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1Blend, CLSID_D2D1Flood, Common::D2D1_BLEND_MODE_COLOR,
    Common::D2D1_BLEND_MODE_LUMINOSITY,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{Error, GUID, HSTRING, Interface, PCWSTR, Result, h, implement};

/// A Direct2D effect described for the compositor.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    id: GUID,
    name: RefCell<HSTRING>,
    properties: Vec<IPropertyValue>,
    sources: Vec<IGraphicsEffectSource>,
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.borrow().clone())
    }
    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.borrow_mut() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        // only for animated properties
        Err(Error::from_hresult(E_INVALIDARG))
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.properties.len() as u32)
    }
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        let p = self.properties.get(index as usize);
        p.cloned().ok_or_else(|| Error::from_hresult(E_BOUNDS))
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        let s = self.sources.get(index as usize);
        s.cloned().ok_or_else(|| Error::from_hresult(E_BOUNDS))
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.sources.len() as u32)
    }
}

fn effect(
    id: GUID,
    properties: Vec<IPropertyValue>,
    sources: Vec<IGraphicsEffectSource>,
) -> IGraphicsEffect {
    Effect {
        id,
        name: RefCell::default(),
        properties,
        sources,
    }
    .into()
}

fn flood(color: Color, opacity: f32) -> Result<IGraphicsEffectSource> {
    let [_, r, g, b] = color.argb().map(|c| c as f32 / 255.0);
    let value = PropertyValue::CreateSingleArray(&[r, g, b, opacity])?;
    effect(CLSID_D2D1Flood, vec![value.cast()?], vec![]).cast()
}

fn blend(
    mode: i32,
    back: IGraphicsEffectSource,
    front: IGraphicsEffectSource,
) -> Result<IGraphicsEffect> {
    let mode = PropertyValue::CreateUInt32(mode as u32)?.cast()?;
    Ok(effect(CLSID_D2D1Blend, vec![mode], vec![back, front]))
}

/// The tint and the luminosity of the acrylic of Windows at `opacity` (`BackgroundOpacity` 10 – 100): 30 is the acrylic
/// as it is; more covers what is behind up to a solid colour at 100, less lets more through.
fn amounts(tint: f32, luminosity: f32, opacity: f64) -> (f32, f32) {
    let o = opacity.clamp(10.0, 100.0) as f32;
    if o >= 30.0 {
        let k = (o - 30.0) / 70.0;
        (tint + (1.0 - tint) * k, luminosity + (1.0 - luminosity) * k)
    } else {
        let k = o / 30.0;
        (tint * k, luminosity * (0.6 + 0.4 * k))
    }
}

/// The brush of a transparent window.
pub fn brush(c: &Compositor, light: bool, opacity: f64) -> Result<CompositionBrush> {
    let (tint, tint_opacity, luminosity) = if light {
        (Color(0xFFFC_FCFC), 0.0, 0.85)
    } else {
        (Color(0xFF2C_2C2C), 0.15, 0.96)
    };
    let (tint_opacity, luminosity) = amounts(tint_opacity, luminosity, opacity);
    let behind = CompositionEffectSourceParameter::Create(h!("Behind"))?.cast()?;
    // the names of the two modes are swapped in Direct2D (WinUI does it the same way)
    let toned = blend(D2D1_BLEND_MODE_COLOR.0, behind, flood(tint, luminosity)?)?;
    let tinted = blend(
        D2D1_BLEND_MODE_LUMINOSITY.0,
        toned.cast()?,
        flood(tint, tint_opacity)?,
    )?;
    let brush = c.CreateEffectFactory(&tinted)?.CreateBrush()?;
    brush.SetSourceParameter(h!("Behind"), &c.CreateHostBackdropBrush()?)?;
    brush.cast()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_amounts_of_the_glass() {
        // 30: the acrylic of Windows; 100: solid; 10: lets more through
        assert_eq!(super::amounts(0.15, 0.96, 30.0), (0.15, 0.96));
        assert_eq!(super::amounts(0.15, 0.96, 100.0), (1.0, 1.0));
        let (t, l) = super::amounts(0.15, 0.96, 10.0);
        assert!(t < 0.15 && l < 0.96);
    }

    /// Windows checks the effects when the brush is made; a window would only fall back to one colour.
    #[test]
    fn windows_takes_the_effects() {
        let ui = crate::Ui::new().unwrap();
        for light in [false, true] {
            super::brush(ui.compositor(), light, 30.0).unwrap();
        }
    }
}
