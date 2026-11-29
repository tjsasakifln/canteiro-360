//! Enhances the native form. The page works without this optional calculation.
use canteiro_contracts::forms::{DecimalKind, format_decimal_pt_br, parse_decimal_pt_br};
use canteiro_domain::{
    decimal::{global_measurement, unit_measurement_with_previous},
    measurement_calculation::{AccumulatedInput, unit_input},
};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Element, Event, HtmlInputElement};

const ROOT: &str = "measurement-workbench";

fn field(row: &Element, selector: &str) -> String {
    row.query_selector(selector)
        .ok()
        .flatten()
        .and_then(|field| field.dyn_into::<HtmlInputElement>().ok())
        .map(|field| field.value().trim().to_owned())
        .unwrap_or_default()
}

fn attr<T: std::str::FromStr>(row: &Element, name: &str) -> Option<T> {
    row.get_attribute(name)?.parse().ok()
}

fn preview(row: &Element) -> Option<Result<String, String>> {
    let qty = field(row, "[data-qty]");
    let pct = field(row, "[data-pct]");
    if qty.is_empty() && pct.is_empty() {
        return Some(Ok("Sem entrada. O acumulado anterior será mantido.".into()));
    }
    if !qty.is_empty() && !pct.is_empty() {
        return Some(Err(
            "Preencha quantidade ou percentual, nunca os dois juntos.".into(),
        ));
    }
    let (previous_amount, current_amount, period_amount, difference, remaining) =
        if row.get_attribute("data-mode").as_deref() == Some("global") {
            let prior: canteiro_domain::decimal::Percent = attr(row, "data-previous")?;
            let base = attr(row, "data-base")?;
            let current = match parse_decimal_pt_br(&pct, DecimalKind::Percent) {
                Ok(v) => match v.canonical.parse::<canteiro_domain::decimal::Percent>() {
                    Ok(n) => n,
                    Err(e) => return Some(Err(e.to_string())),
                },
                Err(e) => return Some(Err(e.message)),
            };
            let values = match global_measurement(base, prior, current) {
                Ok(v) => v,
                Err(e) => return Some(Err(e.to_string())),
            };
            let remaining = "100"
                .parse::<canteiro_domain::decimal::ExactDecimal>()
                .ok()?
                .checked_sub(current.value())
                .ok()?;
            (
                values.previous_accumulated,
                values.current_accumulated,
                values.period_value,
                format!(
                    "{} p.p.",
                    format_decimal_pt_br(
                        &current.value().checked_sub(prior.value()).ok()?.to_string()
                    )
                ),
                format!("{}%", format_decimal_pt_br(&remaining.to_string())),
            )
        } else {
            let contracted = attr(row, "data-base")?;
            let previous = attr(row, "data-previous")?;
            let price = attr(row, "data-price")?;
            let recognized = attr(row, "data-recognized")?;
            let unit = attr(row, "data-unit")?;
            let submitted = if pct.is_empty() {
                match parse_decimal_pt_br(&qty, DecimalKind::Quantity) {
                    Ok(v) => match v.canonical.parse::<canteiro_domain::decimal::Quantity>() {
                        Ok(value) => AccumulatedInput::Quantity { value, unit },
                        Err(e) => return Some(Err(e.to_string())),
                    },
                    Err(e) => return Some(Err(e.message)),
                }
            } else {
                let percent = match parse_decimal_pt_br(&pct, DecimalKind::Percent) {
                    Ok(v) => match v.canonical.parse::<canteiro_domain::decimal::Percent>() {
                        Ok(n) => n,
                        Err(e) => return Some(Err(e.to_string())),
                    },
                    Err(e) => return Some(Err(e.message)),
                };
                AccumulatedInput::Percent { value: percent }
            };
            let current = match unit_input(contracted, unit, submitted) {
                Ok(n) => n,
                Err(e) => return Some(Err(e.to_string())),
            };
            let values = match unit_measurement_with_previous(
                contracted, previous, current, price, recognized,
            ) {
                Ok(v) => v,
                Err(e) => return Some(Err(e.to_string())),
            };
            (
                values.previous_accumulated,
                values.current_accumulated,
                values.period_value,
                format_decimal_pt_br(&values.quantity.to_string()),
                format_decimal_pt_br(&values.remaining_quantity.to_string()),
            )
        };
    let money = |number: canteiro_domain::decimal::Money| {
        format!("R$ {}", format_decimal_pt_br(&number.to_string()))
    };
    Some(Ok(format!(
        "Prévia local · anterior {} · atual {} · período {} · diferença {} · saldo {}",
        money(previous_amount),
        money(current_amount),
        money(period_amount),
        difference,
        remaining
    )))
}

fn on_input(event: Event) {
    let Some(target) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
        return;
    };
    let Ok(Some(row)) = target.closest("[data-measure-row]") else {
        return;
    };
    let Ok(Some(output)) = row.query_selector("[data-measure-output]") else {
        return;
    };
    let Some(value) = preview(&row) else { return };
    match value {
        Ok(message) => output.set_text_content(Some(&message)),
        Err(message) => output.set_text_content(Some(&format!("Confira a entrada. {message}"))),
    }
}

/// Returns true only on the native measurement page. Never hydrate another
/// screen from an authenticated server form that has a different DOM tree.
pub(crate) fn activate() -> bool {
    let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(ROOT))
    else {
        return false;
    };
    let cb = Closure::<dyn FnMut(Event)>::new(on_input);
    if root
        .add_event_listener_with_callback("input", cb.as_ref().unchecked_ref())
        .is_ok()
    {
        cb.forget();
        let _ = root.set_attribute("data-browser-preview", "ready");
    }
    true
}
