pub fn linked() -> String {
    format!("linked: {}", std::any::type_name::<laravel::Application>())
}
