//! Liaisons C écrites à la main : GLib, GTK 3, GDK, Cairo, Pango, gdk-pixbuf, libcurl, X11 (raccourci et capture).
//! Seulement les fonctions utilisées ; les objets restent des pointeurs opaques. Bibliothèques trouvées par
//! pkg-config dans `build.rs`.
#![allow(non_camel_case_types, dead_code, clippy::upper_case_acronyms)]

use std::ffi::{c_char, c_double, c_int, c_long, c_uint, c_ulong, c_void};

pub type gboolean = c_int;
pub type gpointer = *mut c_void;
pub type GCallback = *const c_void;
pub type Obj = *mut c_void;

pub const PANGO_SCALE: f64 = 1024.0;

/// `GtkTargetEntry` : un format proposé par le presse-papiers.
#[repr(C)]
pub struct TargetEntry {
    pub target: *mut c_char,
    pub flags: c_uint,
    pub info: c_uint,
}

// ------------------------------------------------------------------ cairo

pub const CAIRO_FORMAT_ARGB32: c_int = 0;
pub const CAIRO_FORMAT_A8: c_int = 2;
pub const CAIRO_OPERATOR_CLEAR: c_int = 0;
pub const CAIRO_OPERATOR_SOURCE: c_int = 1;
pub const CAIRO_OPERATOR_OVER: c_int = 2;
pub const CAIRO_LINE_CAP_BUTT: c_int = 0;
pub const CAIRO_LINE_CAP_ROUND: c_int = 1;
pub const CAIRO_LINE_JOIN_MITER: c_int = 0;
pub const CAIRO_LINE_JOIN_ROUND: c_int = 1;
pub const CAIRO_FILL_RULE_WINDING: c_int = 0;
pub const CAIRO_ANTIALIAS_DEFAULT: c_int = 0;
pub const CAIRO_ANTIALIAS_NONE: c_int = 1;
pub const CAIRO_ANTIALIAS_GRAY: c_int = 2;
pub const CAIRO_EXTEND_NONE: c_int = 0;
pub const CAIRO_EXTEND_PAD: c_int = 3;
pub const CAIRO_FILTER_FAST: c_int = 0;
pub const CAIRO_FILTER_GOOD: c_int = 1;
pub const CAIRO_FILTER_BILINEAR: c_int = 4;
pub const CAIRO_HINT_STYLE_NONE: c_int = 1;
pub const CAIRO_HINT_METRICS_OFF: c_int = 1;
pub const CAIRO_HINT_METRICS_ON: c_int = 2;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct cairo_matrix_t {
    pub xx: c_double,
    pub yx: c_double,
    pub xy: c_double,
    pub yy: c_double,
    pub x0: c_double,
    pub y0: c_double,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct cairo_rectangle_int_t {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
}

#[link(name = "cairo")]
extern "C" {
    pub fn cairo_image_surface_create(format: c_int, w: c_int, h: c_int) -> Obj;
    pub fn cairo_image_surface_create_for_data(data: *mut u8, format: c_int, w: c_int, h: c_int, stride: c_int) -> Obj;
    pub fn cairo_image_surface_get_data(s: Obj) -> *mut u8;
    pub fn cairo_image_surface_get_width(s: Obj) -> c_int;
    pub fn cairo_image_surface_get_height(s: Obj) -> c_int;
    pub fn cairo_image_surface_get_stride(s: Obj) -> c_int;
    pub fn cairo_format_stride_for_width(format: c_int, w: c_int) -> c_int;
    pub fn cairo_surface_flush(s: Obj);
    pub fn cairo_surface_mark_dirty(s: Obj);
    pub fn cairo_surface_reference(s: Obj) -> Obj;
    pub fn cairo_surface_destroy(s: Obj);
    pub fn cairo_surface_status(s: Obj) -> c_int;
    pub fn cairo_create(s: Obj) -> Obj;
    pub fn cairo_destroy(cr: Obj);
    pub fn cairo_status(cr: Obj) -> c_int;
    pub fn cairo_save(cr: Obj);
    pub fn cairo_restore(cr: Obj);
    pub fn cairo_set_matrix(cr: Obj, m: *const cairo_matrix_t);
    pub fn cairo_identity_matrix(cr: Obj);
    pub fn cairo_translate(cr: Obj, x: c_double, y: c_double);
    pub fn cairo_scale(cr: Obj, x: c_double, y: c_double);
    pub fn cairo_set_operator(cr: Obj, op: c_int);
    pub fn cairo_set_source_rgba(cr: Obj, r: c_double, g: c_double, b: c_double, a: c_double);
    pub fn cairo_set_source(cr: Obj, p: Obj);
    pub fn cairo_set_source_surface(cr: Obj, s: Obj, x: c_double, y: c_double);
    pub fn cairo_set_antialias(cr: Obj, a: c_int);
    pub fn cairo_set_fill_rule(cr: Obj, r: c_int);
    pub fn cairo_set_line_width(cr: Obj, w: c_double);
    pub fn cairo_set_line_cap(cr: Obj, c: c_int);
    pub fn cairo_set_line_join(cr: Obj, j: c_int);
    pub fn cairo_new_path(cr: Obj);
    pub fn cairo_new_sub_path(cr: Obj);
    pub fn cairo_move_to(cr: Obj, x: c_double, y: c_double);
    pub fn cairo_line_to(cr: Obj, x: c_double, y: c_double);
    pub fn cairo_curve_to(cr: Obj, a: c_double, b: c_double, c: c_double, d: c_double, x: c_double, y: c_double);
    pub fn cairo_arc(cr: Obj, cx: c_double, cy: c_double, r: c_double, a1: c_double, a2: c_double);
    pub fn cairo_close_path(cr: Obj);
    pub fn cairo_rectangle(cr: Obj, x: c_double, y: c_double, w: c_double, h: c_double);
    pub fn cairo_get_current_point(cr: Obj, x: *mut c_double, y: *mut c_double);
    pub fn cairo_has_current_point(cr: Obj) -> c_int;
    pub fn cairo_fill(cr: Obj);
    pub fn cairo_stroke(cr: Obj);
    pub fn cairo_paint(cr: Obj);
    pub fn cairo_paint_with_alpha(cr: Obj, a: c_double);
    pub fn cairo_mask(cr: Obj, p: Obj);
    pub fn cairo_mask_surface(cr: Obj, s: Obj, x: c_double, y: c_double);
    pub fn cairo_clip(cr: Obj);
    pub fn cairo_reset_clip(cr: Obj);
    pub fn cairo_push_group(cr: Obj);
    pub fn cairo_pop_group_to_source(cr: Obj);
    pub fn cairo_pattern_create_linear(x0: c_double, y0: c_double, x1: c_double, y1: c_double) -> Obj;
    pub fn cairo_pattern_create_radial(
        cx0: c_double,
        cy0: c_double,
        r0: c_double,
        cx1: c_double,
        cy1: c_double,
        r1: c_double,
    ) -> Obj;
    pub fn cairo_pattern_create_for_surface(s: Obj) -> Obj;
    pub fn cairo_pattern_add_color_stop_rgba(p: Obj, at: c_double, r: c_double, g: c_double, b: c_double, a: c_double);
    pub fn cairo_pattern_set_matrix(p: Obj, m: *const cairo_matrix_t);
    pub fn cairo_pattern_set_extend(p: Obj, e: c_int);
    pub fn cairo_pattern_set_filter(p: Obj, f: c_int);
    pub fn cairo_pattern_destroy(p: Obj);
    pub fn cairo_font_options_create() -> Obj;
    pub fn cairo_font_options_set_antialias(o: Obj, a: c_int);
    pub fn cairo_font_options_set_hint_style(o: Obj, h: c_int);
    pub fn cairo_font_options_set_hint_metrics(o: Obj, h: c_int);
    pub fn cairo_font_options_destroy(o: Obj);
    pub fn cairo_copy_path(cr: Obj) -> Obj;
    pub fn cairo_append_path(cr: Obj, path: Obj);
    pub fn cairo_path_destroy(path: Obj);
    pub fn cairo_region_create() -> Obj;
    pub fn cairo_region_union_rectangle(r: Obj, rect: *const cairo_rectangle_int_t) -> c_int;
    pub fn cairo_region_destroy(r: Obj);
}

// ------------------------------------------------------------------ pango

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct PangoRectangle {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
}

pub const PANGO_WRAP_WORD_CHAR: c_int = 2;
pub const PANGO_ELLIPSIZE_NONE: c_int = 0;
pub const PANGO_ELLIPSIZE_END: c_int = 3;
pub const PANGO_ALIGN_LEFT: c_int = 0;
pub const PANGO_ALIGN_CENTER: c_int = 1;
pub const PANGO_STYLE_ITALIC: c_int = 2;
pub const PANGO_UNDERLINE_SINGLE: c_int = 1;

/// Début commun des attributs Pango : de quoi régler leur étendue (octets).
#[repr(C)]
pub struct PangoAttribute {
    pub klass: *const c_void,
    pub start_index: c_uint,
    pub end_index: c_uint,
}

#[link(name = "pango-1.0")]
extern "C" {
    pub fn pango_font_description_new() -> Obj;
    pub fn pango_font_description_free(d: Obj);
    pub fn pango_font_description_set_family(d: Obj, f: *const c_char);
    pub fn pango_font_description_set_weight(d: Obj, w: c_int);
    pub fn pango_font_description_set_absolute_size(d: Obj, s: c_double);
    pub fn pango_font_map_create_context(m: Obj) -> Obj;
    pub fn pango_context_set_round_glyph_positions(c: Obj, on: gboolean);
    pub fn pango_context_set_language(c: Obj, l: Obj);
    pub fn pango_language_from_string(s: *const c_char) -> Obj;
    pub fn pango_layout_new(c: Obj) -> Obj;
    pub fn pango_layout_set_text(l: Obj, t: *const c_char, len: c_int);
    pub fn pango_layout_set_font_description(l: Obj, d: Obj);
    pub fn pango_layout_set_width(l: Obj, w: c_int);
    pub fn pango_layout_set_wrap(l: Obj, w: c_int);
    pub fn pango_layout_set_ellipsize(l: Obj, e: c_int);
    pub fn pango_layout_set_alignment(l: Obj, a: c_int);
    pub fn pango_layout_set_attributes(l: Obj, a: Obj);
    pub fn pango_layout_get_attributes(l: Obj) -> Obj;
    pub fn pango_layout_set_single_paragraph_mode(l: Obj, on: gboolean);
    pub fn pango_layout_get_extents(l: Obj, ink: *mut PangoRectangle, logical: *mut PangoRectangle);
    pub fn pango_layout_get_line_count(l: Obj) -> c_int;
    pub fn pango_layout_get_baseline(l: Obj) -> c_int;
    pub fn pango_layout_index_to_pos(l: Obj, index: c_int, pos: *mut PangoRectangle);
    pub fn pango_layout_xy_to_index(l: Obj, x: c_int, y: c_int, index: *mut c_int, trailing: *mut c_int) -> gboolean;
    pub fn pango_layout_get_line_readonly(l: Obj, line: c_int) -> Obj;
    pub fn pango_layout_line_get_x_ranges(line: Obj, start: c_int, end: c_int, ranges: *mut *mut c_int, n: *mut c_int);
    pub fn pango_layout_line_get_start_index(line: Obj) -> c_int;
    pub fn pango_layout_line_get_length(line: Obj) -> c_int;
    pub fn pango_layout_get_iter(l: Obj) -> Obj;
    pub fn pango_layout_iter_free(i: Obj);
    pub fn pango_layout_iter_next_line(i: Obj) -> gboolean;
    pub fn pango_layout_iter_get_line_yrange(i: Obj, y0: *mut c_int, y1: *mut c_int);
    pub fn pango_layout_iter_get_baseline(i: Obj) -> c_int;
    pub fn pango_layout_iter_get_index(i: Obj) -> c_int;
    pub fn pango_attr_list_new() -> Obj;
    pub fn pango_attr_list_unref(a: Obj);
    pub fn pango_attr_list_copy(a: Obj) -> Obj;
    pub fn pango_attr_list_insert(a: Obj, attr: *mut PangoAttribute);
    pub fn pango_attr_list_change(a: Obj, attr: *mut PangoAttribute);
    pub fn pango_attr_weight_new(w: c_int) -> *mut PangoAttribute;
    pub fn pango_attr_style_new(s: c_int) -> *mut PangoAttribute;
    pub fn pango_attr_family_new(f: *const c_char) -> *mut PangoAttribute;
    pub fn pango_attr_size_new_absolute(s: c_int) -> *mut PangoAttribute;
    pub fn pango_attr_underline_new(u: c_int) -> *mut PangoAttribute;
    pub fn pango_attr_strikethrough_new(on: gboolean) -> *mut PangoAttribute;
    pub fn pango_attr_letter_spacing_new(s: c_int) -> *mut PangoAttribute;
    pub fn pango_attr_font_features_new(f: *const c_char) -> *mut PangoAttribute;
    pub fn pango_attr_line_height_new_absolute(h: c_int) -> *mut PangoAttribute;
    pub fn pango_attr_foreground_new(r: u16, g: u16, b: u16) -> *mut PangoAttribute;
    pub fn pango_attr_foreground_alpha_new(a: u16) -> *mut PangoAttribute;
}

#[link(name = "pangocairo-1.0")]
extern "C" {
    pub fn pango_cairo_font_map_get_default() -> Obj;
    pub fn pango_cairo_context_set_font_options(c: Obj, o: Obj);
    pub fn pango_cairo_context_set_resolution(c: Obj, dpi: c_double);
    pub fn pango_cairo_show_layout(cr: Obj, l: Obj);
}

// ------------------------------------------------------------------ glib, gobject

#[repr(C)]
pub struct GSList {
    pub data: gpointer,
    pub next: *mut GSList,
}

#[repr(C)]
pub struct GError {
    pub domain: u32,
    pub code: c_int,
    pub message: *mut c_char,
}

#[link(name = "glib-2.0")]
extern "C" {
    pub fn g_main_context_iteration(ctx: Obj, may_block: gboolean) -> gboolean;
    pub fn g_main_context_pending(ctx: Obj) -> gboolean;
    pub fn g_main_context_wakeup(ctx: Obj);
    pub fn g_main_context_default() -> Obj;
    pub fn g_timeout_add(ms: c_uint, f: extern "C" fn(gpointer) -> gboolean, data: gpointer) -> c_uint;
    pub fn g_source_remove(id: c_uint) -> gboolean;
    pub fn g_idle_add(f: extern "C" fn(gpointer) -> gboolean, data: gpointer) -> c_uint;
    pub fn g_free(p: gpointer);
    pub fn g_filename_from_uri(uri: *const c_char, host: *mut *mut c_char, err: *mut *mut GError) -> *mut c_char;
    pub fn g_setenv(k: *const c_char, v: *const c_char, overwrite: gboolean) -> gboolean;
    pub fn g_error_free(e: *mut GError);
    pub fn g_slist_free(l: *mut GSList);
    pub fn g_strfreev(l: *mut *mut c_char);
    pub fn g_variant_unref(v: Obj);
    pub fn g_variant_new(fmt: *const c_char, ...) -> Obj;
    pub fn g_variant_get(v: Obj, fmt: *const c_char, ...);
    pub fn g_variant_get_child_value(v: Obj, i: usize) -> Obj;
    pub fn g_variant_n_children(v: Obj) -> usize;
    pub fn g_variant_get_variant(v: Obj) -> Obj;
    pub fn g_variant_get_string(v: Obj, len: *mut usize) -> *const c_char;
    pub fn g_variant_get_int64(v: Obj) -> i64;
    pub fn g_variant_get_uint64(v: Obj) -> u64;
    pub fn g_variant_get_int32(v: Obj) -> i32;
    pub fn g_variant_get_double(v: Obj) -> f64;
    pub fn g_variant_get_boolean(v: Obj) -> gboolean;
    pub fn g_variant_is_of_type(v: Obj, t: *const c_char) -> gboolean;
    pub fn g_variant_get_type_string(v: Obj) -> *const c_char;
    pub fn g_variant_lookup_value(dict: Obj, key: *const c_char, t: *const c_char) -> Obj;
    pub fn g_variant_get_strv(v: Obj, len: *mut usize) -> *mut *const c_char;
    pub fn g_variant_new_string(s: *const c_char) -> Obj;
    pub fn g_variant_new_tuple(children: *const Obj, n: usize) -> Obj;
    pub fn g_variant_new_object_path(s: *const c_char) -> Obj;
    pub fn g_variant_new_int64(v: i64) -> Obj;
    pub fn g_variant_new_double(v: f64) -> Obj;
    pub fn g_variant_new_variant(v: Obj) -> Obj;
    pub fn g_variant_ref_sink(v: Obj) -> Obj;
}

#[link(name = "gobject-2.0")]
extern "C" {
    pub fn g_object_unref(o: Obj);
    pub fn g_object_ref(o: Obj) -> Obj;
    pub fn g_signal_connect_data(
        instance: Obj,
        signal: *const c_char,
        handler: GCallback,
        data: gpointer,
        destroy: gpointer,
        flags: c_int,
    ) -> c_ulong;
}

#[link(name = "gio-2.0")]
extern "C" {
    pub fn g_bus_get_sync(bus: c_int, cancel: Obj, err: *mut *mut GError) -> Obj;
    pub fn g_dbus_connection_call_sync(
        conn: Obj,
        bus_name: *const c_char,
        path: *const c_char,
        iface: *const c_char,
        method: *const c_char,
        params: Obj,
        reply_type: *const c_char,
        flags: c_int,
        timeout_ms: c_int,
        cancel: Obj,
        err: *mut *mut GError,
    ) -> Obj;
}

// ------------------------------------------------------------------ gdk, gtk

pub const GDK_BUTTON_PRESS: c_int = 4;
pub const GDK_2BUTTON_PRESS: c_int = 5;
pub const GDK_BUTTON_RELEASE: c_int = 7;
pub const GDK_SHIFT_MASK: c_uint = 1;
pub const GDK_CONTROL_MASK: c_uint = 4;
pub const GDK_MOD1_MASK: c_uint = 8;
pub const GDK_BUTTON1_MASK: c_uint = 1 << 8;
pub const GDK_BUTTON3_MASK: c_uint = 1 << 10;
pub const GDK_MOD5_MASK: c_uint = 1 << 7;
pub const GDK_POINTER_MOTION_MASK: c_int = 1 << 2;
pub const GDK_BUTTON_PRESS_MASK: c_int = 1 << 8;
pub const GDK_BUTTON_RELEASE_MASK: c_int = 1 << 9;
pub const GDK_KEY_PRESS_MASK: c_int = 1 << 10;
pub const GDK_ENTER_NOTIFY_MASK: c_int = 1 << 12;
pub const GDK_LEAVE_NOTIFY_MASK: c_int = 1 << 13;
pub const GDK_SCROLL_MASK: c_int = 1 << 21;
pub const GDK_SMOOTH_SCROLL_MASK: c_int = 1 << 23;
pub const GDK_SCROLL_UP: c_int = 0;
pub const GDK_SCROLL_DOWN: c_int = 1;
pub const GDK_SCROLL_SMOOTH: c_int = 4;
pub const GDK_ACTION_COPY: c_int = 1 << 1;
pub const GDK_WINDOW_TYPE_HINT_DOCK: c_int = 6;
pub const GTK_WINDOW_TOPLEVEL: c_int = 0;
pub const GTK_WINDOW_POPUP: c_int = 1;
pub const GDK_LEFT_PTR: c_int = 68;
pub const GDK_HAND2: c_int = 60;
pub const GDK_XTERM: c_int = 152;

#[repr(C)]
pub struct GdkRectangle {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
}

#[repr(C)]
pub struct GtkTargetEntry {
    pub target: *const c_char,
    pub flags: c_uint,
    pub info: c_uint,
}

#[link(name = "gdk-3")]
extern "C" {
    pub fn gdk_set_allowed_backends(b: *const c_char);
    pub fn gdk_display_get_default() -> Obj;
    pub fn gdk_display_get_n_monitors(d: Obj) -> c_int;
    pub fn gdk_display_get_monitor(d: Obj, i: c_int) -> Obj;
    pub fn gdk_display_get_primary_monitor(d: Obj) -> Obj;
    pub fn gdk_display_get_monitor_at_point(d: Obj, x: c_int, y: c_int) -> Obj;
    pub fn gdk_display_get_default_seat(d: Obj) -> Obj;
    pub fn gdk_display_get_default_screen(d: Obj) -> Obj;
    pub fn gdk_seat_get_pointer(s: Obj) -> Obj;
    pub fn gdk_device_get_position(dev: Obj, screen: *mut Obj, x: *mut c_int, y: *mut c_int);
    pub fn gdk_window_get_device_position(w: Obj, dev: Obj, x: *mut c_int, y: *mut c_int, mask: *mut c_uint) -> Obj;
    pub fn gdk_get_default_root_window() -> Obj;
    pub fn gdk_monitor_get_geometry(m: Obj, r: *mut GdkRectangle);
    pub fn gdk_monitor_get_scale_factor(m: Obj) -> c_int;
    pub fn gdk_screen_get_rgba_visual(s: Obj) -> Obj;
    pub fn gdk_screen_get_resolution(s: Obj) -> c_double;
    pub fn gdk_screen_get_active_window(s: Obj) -> Obj;
    pub fn gdk_window_get_frame_extents(w: Obj, r: *mut GdkRectangle);
    pub fn gdk_window_get_toplevel(w: Obj) -> Obj;
    pub fn gdk_window_input_shape_combine_region(w: Obj, region: Obj, x: c_int, y: c_int);
    pub fn gdk_window_set_cursor(w: Obj, c: Obj);
    pub fn gdk_window_invalidate_rect(w: Obj, r: *const GdkRectangle, children: gboolean);
    pub fn gdk_window_process_updates(w: Obj, children: gboolean);
    pub fn gdk_cursor_new_for_display(d: Obj, t: c_int) -> Obj;
    pub fn gdk_event_get_event_type(e: Obj) -> c_int;
    pub fn gdk_event_get_coords(e: Obj, x: *mut c_double, y: *mut c_double) -> gboolean;
    pub fn gdk_event_get_button(e: Obj, b: *mut c_uint) -> gboolean;
    pub fn gdk_event_get_state(e: Obj, s: *mut c_uint) -> gboolean;
    pub fn gdk_event_get_keyval(e: Obj, k: *mut c_uint) -> gboolean;
    pub fn gdk_event_get_scroll_direction(e: Obj, d: *mut c_int) -> gboolean;
    pub fn gdk_event_get_scroll_deltas(e: Obj, x: *mut c_double, y: *mut c_double) -> gboolean;
    pub fn gdk_event_get_pointer_emulated(e: Obj) -> gboolean;
    pub fn gdk_keyval_to_lower(k: c_uint) -> c_uint;
    pub fn gdk_drag_status(ctx: Obj, action: c_int, time: u32);
    pub fn gdk_x11_get_default_xdisplay() -> *mut c_void;
    pub fn gdk_x11_get_default_root_xwindow() -> c_ulong;
    pub fn gdk_x11_window_get_xid(w: Obj) -> c_ulong;
    pub fn gdk_x11_display_error_trap_push(d: Obj);
    pub fn gdk_x11_display_error_trap_pop(d: Obj) -> c_int;
    pub fn gdk_window_add_filter(w: Obj, f: extern "C" fn(gpointer, gpointer, gpointer) -> c_int, data: gpointer);
    pub fn gdk_cairo_set_source_pixbuf(cr: Obj, p: Obj, x: c_double, y: c_double);
    pub fn gdk_atom_intern(name: *const c_char, only_if_exists: gboolean) -> Obj;
    pub fn gdk_window_get_origin(w: Obj, x: *mut c_int, y: *mut c_int) -> c_int;
}

#[link(name = "gtk-3")]
extern "C" {
    pub fn gtk_init_check(argc: *mut c_int, argv: *mut *mut *mut c_char) -> gboolean;
    pub fn gtk_window_new(t: c_int) -> Obj;
    pub fn gtk_window_set_title(w: Obj, t: *const c_char);
    pub fn gtk_window_set_decorated(w: Obj, on: gboolean);
    pub fn gtk_window_set_keep_above(w: Obj, on: gboolean);
    pub fn gtk_window_set_skip_taskbar_hint(w: Obj, on: gboolean);
    pub fn gtk_window_set_skip_pager_hint(w: Obj, on: gboolean);
    pub fn gtk_window_set_accept_focus(w: Obj, on: gboolean);
    pub fn gtk_window_set_focus_on_map(w: Obj, on: gboolean);
    pub fn gtk_window_stick(w: Obj);
    pub fn gtk_widget_get_opacity(w: Obj) -> f64;
    pub fn gtk_widget_set_opacity(w: Obj, opacity: f64);
    pub fn gtk_window_set_default_size(w: Obj, width: c_int, height: c_int);
    pub fn gtk_window_move(w: Obj, x: c_int, y: c_int);
    pub fn gtk_window_resize(w: Obj, width: c_int, height: c_int);
    pub fn gtk_window_present(w: Obj);
    pub fn gtk_window_present_with_time(w: Obj, t: u32);
    pub fn gtk_window_is_active(w: Obj) -> gboolean;
    pub fn gtk_window_set_icon(w: Obj, p: Obj);
    pub fn gtk_window_set_default_icon(p: Obj);
    pub fn gtk_widget_set_app_paintable(w: Obj, on: gboolean);
    pub fn gtk_widget_set_visual(w: Obj, v: Obj);
    pub fn gtk_widget_get_screen(w: Obj) -> Obj;
    pub fn gtk_widget_get_window(w: Obj) -> Obj;
    pub fn gtk_widget_add_events(w: Obj, e: c_int);
    pub fn gtk_widget_realize(w: Obj);
    pub fn gtk_widget_show(w: Obj);
    pub fn gtk_widget_hide(w: Obj);
    pub fn gtk_widget_destroy(w: Obj);
    pub fn gtk_widget_set_can_focus(w: Obj, on: gboolean);
    pub fn gtk_widget_grab_focus(w: Obj);
    pub fn gtk_widget_queue_draw(w: Obj);
    pub fn gtk_widget_queue_draw_area(w: Obj, x: c_int, y: c_int, width: c_int, height: c_int);
    pub fn gtk_widget_get_visible(w: Obj) -> gboolean;
    pub fn gtk_widget_get_mapped(w: Obj) -> gboolean;
    pub fn gtk_widget_set_size_request(w: Obj, width: c_int, height: c_int);
    pub fn gtk_im_multicontext_new() -> Obj;
    pub fn gtk_im_context_set_client_window(c: Obj, w: Obj);
    pub fn gtk_im_context_filter_keypress(c: Obj, e: Obj) -> gboolean;
    pub fn gtk_im_context_focus_in(c: Obj);
    pub fn gtk_im_context_focus_out(c: Obj);
    pub fn gtk_im_context_reset(c: Obj);
    pub fn gtk_clipboard_get_default(d: Obj) -> Obj;
    pub fn gtk_clipboard_wait_for_text(c: Obj) -> *mut c_char;
    pub fn gtk_clipboard_set_text(c: Obj, t: *const c_char, len: c_int);
    pub fn gtk_clipboard_store(c: Obj);
    pub fn gtk_clipboard_clear(c: Obj);
    pub fn gtk_clipboard_set_with_data(
        c: Obj,
        targets: *const TargetEntry,
        n: c_uint,
        get: unsafe extern "C" fn(Obj, Obj, c_uint, Obj),
        clear: unsafe extern "C" fn(Obj, Obj),
        data: Obj,
    ) -> gboolean;
    pub fn gtk_selection_data_set(d: Obj, kind: Obj, format: c_int, data: *const u8, len: c_int);
    pub fn gtk_selection_data_set_text(d: Obj, t: *const c_char, len: c_int) -> gboolean;
    pub fn gtk_menu_new() -> Obj;
    pub fn gtk_menu_item_new_with_label(l: *const c_char) -> Obj;
    pub fn gtk_check_menu_item_new_with_label(l: *const c_char) -> Obj;
    pub fn gtk_check_menu_item_set_active(m: Obj, on: gboolean);
    pub fn gtk_separator_menu_item_new() -> Obj;
    pub fn gtk_menu_shell_append(m: Obj, item: Obj);
    pub fn gtk_menu_popup_at_pointer(m: Obj, e: Obj);
    pub fn gtk_widget_show_all(w: Obj);
    pub fn gtk_drag_dest_set(w: Obj, flags: c_int, targets: *const GtkTargetEntry, n: c_int, actions: c_int);
    pub fn gtk_drag_get_data(w: Obj, ctx: Obj, target: Obj, time: u32);
    pub fn gtk_drag_finish(ctx: Obj, success: gboolean, del: gboolean, time: u32);
    pub fn gtk_drag_dest_find_target(w: Obj, ctx: Obj, list: Obj) -> Obj;
    pub fn gtk_selection_data_get_uris(s: Obj) -> *mut *mut c_char;
    pub fn gtk_file_chooser_dialog_new(title: *const c_char, parent: Obj, action: c_int, first: *const c_char, ...) -> Obj;
    pub fn gtk_file_chooser_set_select_multiple(c: Obj, on: gboolean);
    pub fn gtk_file_chooser_add_filter(c: Obj, f: Obj);
    pub fn gtk_file_filter_new() -> Obj;
    pub fn gtk_file_filter_set_name(f: Obj, name: *const c_char);
    pub fn gtk_file_filter_add_mime_type(f: Obj, mime: *const c_char);
    pub fn gtk_file_chooser_get_filenames(c: Obj) -> *mut GSList;
    pub fn gtk_dialog_run(d: Obj) -> c_int;
    pub fn gtk_status_icon_new_from_pixbuf(p: Obj) -> Obj;
    pub fn gtk_status_icon_set_tooltip_text(s: Obj, t: *const c_char);
    pub fn gtk_status_icon_set_visible(s: Obj, on: gboolean);
    pub fn gtk_get_current_event_time() -> u32;
    pub fn gtk_main_do_event(e: Obj);
}

#[link(name = "gdk_pixbuf-2.0")]
extern "C" {
    pub fn gdk_pixbuf_new_from_data(
        data: *const u8,
        colorspace: c_int,
        has_alpha: gboolean,
        bits: c_int,
        w: c_int,
        h: c_int,
        stride: c_int,
        destroy: gpointer,
        destroy_data: gpointer,
    ) -> Obj;
    pub fn gdk_pixbuf_loader_new() -> Obj;
    pub fn gdk_pixbuf_loader_write(l: Obj, buf: *const u8, n: usize, err: *mut *mut GError) -> gboolean;
    pub fn gdk_pixbuf_loader_close(l: Obj, err: *mut *mut GError) -> gboolean;
    pub fn gdk_pixbuf_loader_get_pixbuf(l: Obj) -> Obj;
    pub fn gdk_pixbuf_apply_embedded_orientation(p: Obj) -> Obj;
    pub fn gdk_pixbuf_get_width(p: Obj) -> c_int;
    pub fn gdk_pixbuf_get_height(p: Obj) -> c_int;
    pub fn gdk_pixbuf_get_from_window(w: Obj, x: c_int, y: c_int, width: c_int, height: c_int) -> Obj;
    pub fn gdk_pixbuf_get_rowstride(p: Obj) -> c_int;
    pub fn gdk_pixbuf_get_n_channels(p: Obj) -> c_int;
    pub fn gdk_pixbuf_get_has_alpha(p: Obj) -> gboolean;
    pub fn gdk_pixbuf_get_pixels(p: Obj) -> *mut u8;
    pub fn gdk_pixbuf_scale_simple(p: Obj, w: c_int, h: c_int, interp: c_int) -> Obj;
    pub fn gdk_pixbuf_save_to_buffer(p: Obj, buf: *mut *mut c_char, size: *mut usize, kind: *const c_char, err: *mut *mut GError, ...) -> gboolean;
}

// ------------------------------------------------------------------ X11 (raccourci global, capture d'écran)

pub type XDisplay = c_void;
pub const X_KEY_PRESS: c_int = 2;
pub const XK_SPACE: c_ulong = 0x20;
pub const CONTROL_MASK: c_uint = 1 << 2;
pub const MOD1_MASK: c_uint = 1 << 3;
pub const LOCK_MASK: c_uint = 1 << 1;
pub const MOD2_MASK: c_uint = 1 << 4;
pub const GRAB_MODE_ASYNC: c_int = 1;
pub const Z_PIXMAP: c_int = 2;
pub const ALL_PLANES: c_ulong = !0;

#[repr(C)]
pub struct XKeyEvent {
    pub kind: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut XDisplay,
    pub window: c_ulong,
    pub root: c_ulong,
    pub subwindow: c_ulong,
    pub time: c_ulong,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub keycode: c_uint,
    pub same_screen: c_int,
}

#[repr(C)]
pub struct XImage {
    pub width: c_int,
    pub height: c_int,
    pub xoffset: c_int,
    pub format: c_int,
    pub data: *mut c_char,
    pub byte_order: c_int,
    pub bitmap_unit: c_int,
    pub bitmap_bit_order: c_int,
    pub bitmap_pad: c_int,
    pub depth: c_int,
    pub bytes_per_line: c_int,
    pub bits_per_pixel: c_int,
    pub red_mask: c_ulong,
    pub green_mask: c_ulong,
    pub blue_mask: c_ulong,
    pub obdata: *mut c_char,
    pub f: [*mut c_void; 6],
}

#[link(name = "X11")]
extern "C" {
    pub fn XKeysymToKeycode(d: *mut XDisplay, k: c_ulong) -> u8;
    pub fn XGrabKey(d: *mut XDisplay, code: c_int, mods: c_uint, win: c_ulong, owner: c_int, pm: c_int, km: c_int) -> c_int;
    pub fn XSync(d: *mut XDisplay, discard: c_int) -> c_int;
    pub fn XGetImage(d: *mut XDisplay, w: c_ulong, x: c_int, y: c_int, width: c_uint, height: c_uint, planes: c_ulong, format: c_int) -> *mut XImage;
    pub fn XDestroyImage(i: *mut XImage) -> c_int;
    pub fn XDefaultScreen(d: *mut XDisplay) -> c_int;
    pub fn XDisplayWidth(d: *mut XDisplay, s: c_int) -> c_int;
    pub fn XDisplayHeight(d: *mut XDisplay, s: c_int) -> c_int;
    pub fn XInitThreads() -> c_int;
    pub fn XOpenDisplay(name: *const c_char) -> *mut XDisplay;
    pub fn XCloseDisplay(d: *mut XDisplay) -> c_int;
    pub fn XDefaultRootWindow(d: *mut XDisplay) -> c_ulong;
}

// ------------------------------------------------------------------ libcurl

pub type CURL = c_void;
pub const CURLOPT_URL: c_int = 10002;
pub const CURLOPT_HTTPHEADER: c_int = 10023;
pub const CURLOPT_POSTFIELDS: c_int = 10015;
pub const CURLOPT_POSTFIELDSIZE_LARGE: c_int = 30120;
pub const CURLOPT_CUSTOMREQUEST: c_int = 10036;
pub const CURLOPT_WRITEFUNCTION: c_int = 20011;
pub const CURLOPT_WRITEDATA: c_int = 10001;
pub const CURLOPT_TIMEOUT_MS: c_int = 155;
pub const CURLOPT_CONNECTTIMEOUT_MS: c_int = 156;
pub const CURLOPT_FOLLOWLOCATION: c_int = 52;
pub const CURLOPT_MAXREDIRS: c_int = 68;
pub const CURLOPT_REDIR_PROTOCOLS: c_int = 182;
pub const CURLPROTO_HTTPS: c_long = 2;
pub const CURLOPT_USERAGENT: c_int = 10018;
pub const CURLOPT_NOSIGNAL: c_int = 99;
pub const CURLOPT_XFERINFOFUNCTION: c_int = 20219;
pub const CURLOPT_XFERINFODATA: c_int = 10057;
pub const CURLOPT_NOPROGRESS: c_int = 43;
pub const CURLOPT_ACCEPT_ENCODING: c_int = 10102;
pub const CURLOPT_LOW_SPEED_LIMIT: c_int = 19;
pub const CURLOPT_LOW_SPEED_TIME: c_int = 20;
pub const CURLINFO_RESPONSE_CODE: c_int = 0x200002;
pub const CURLINFO_CONTENT_LENGTH_DOWNLOAD_T: c_int = 0x600000 + 15;
pub const CURL_GLOBAL_DEFAULT: c_long = 3;
pub const CURLE_OK: c_int = 0;
pub const CURLE_ABORTED_BY_CALLBACK: c_int = 42;
pub const CURLE_WRITE_ERROR: c_int = 23;

#[repr(C)]
pub struct curl_slist {
    pub data: *mut c_char,
    pub next: *mut curl_slist,
}

#[link(name = "curl")]
extern "C" {
    pub fn curl_global_init(flags: c_long) -> c_int;
    pub fn curl_easy_init() -> *mut CURL;
    pub fn curl_easy_cleanup(c: *mut CURL);
    pub fn curl_easy_reset(curl: *mut CURL);
    pub fn curl_easy_setopt(c: *mut CURL, opt: c_int, ...) -> c_int;
    pub fn curl_easy_perform(c: *mut CURL) -> c_int;
    pub fn curl_easy_getinfo(c: *mut CURL, info: c_int, ...) -> c_int;
    pub fn curl_easy_strerror(code: c_int) -> *const c_char;
    pub fn curl_slist_append(l: *mut curl_slist, s: *const c_char) -> *mut curl_slist;
    pub fn curl_slist_free_all(l: *mut curl_slist);
}

// ------------------------------------------------------------------ libc

extern "C" {
    pub fn malloc_trim(pad: usize) -> c_int;
}

/// Chaîne C (terminée par zéro) à partir d'un texte Rust ; les zéros internes sont retirés.
pub fn cstr(s: &str) -> std::ffi::CString {
    std::ffi::CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// Texte d'une chaîne C (vide si nulle).
pub unsafe fn text(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// Branche un signal GObject sur une fonction C.
pub unsafe fn connect(o: Obj, signal: &str, f: GCallback, data: gpointer) -> c_ulong {
    let s = cstr(signal);
    g_signal_connect_data(o, s.as_ptr(), f, data, std::ptr::null_mut(), 0)
}
