fn main() {
    let t = rig_model::defaults::guitar::guitar_rig_template();
    let s = rig_grid::conversion::template_to_grid_slots(&t);
    println!("{} slots", s.len());
    for x in s.iter().take(5) {
        println!(
            "{:?} {:?} col{} row{} tmpl={}",
            x.block_type, x.block_preset_name, x.col, x.row, x.is_template
        );
    }
}
