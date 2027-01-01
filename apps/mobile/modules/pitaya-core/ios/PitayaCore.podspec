library = '${PODS_CONFIGURATION_BUILD_DIR}/PitayaCoreRust/libmobile_core.a'
# The engine of the plugins has no build for the simulator of an Intel Mac.
without_intel = { 'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'x86_64' }

Pod::Spec.new do |s|
  s.name           = 'PitayaCore'
  s.version        = '1.0.0'
  s.summary        = 'The core of Pitaya in Rust'
  s.author         = 'Pitaya'
  s.homepage       = 'https://pitaya.software'
  s.license        = 'AGPL-3.0-or-later'
  s.platforms      = { :ios => '16.4' }
  s.source         = { git: '' }
  s.static_framework = true
  s.dependency 'ExpoModulesCore'
  # What the core links to, by `cargo rustc -- --print native-static-libs`.
  s.frameworks     = 'CoreFoundation', 'CoreText', 'Foundation', 'Security'
  s.libraries      = 'c++', 'iconv'
  s.source_files   = '**/*.{h,swift}'
  s.script_phase   = {
    :name => 'Build the core in Rust',
    :script => 'bash "${PODS_TARGET_SRCROOT}/../build-core.sh" ios',
    :execution_position => :before_compile,
    :always_out_of_date => '1',
    :output_files => [library],
  }
  s.pod_target_xcconfig  = without_intel.merge('ENABLE_USER_SCRIPT_SANDBOXING' => 'NO')
  s.user_target_xcconfig = without_intel.merge('OTHER_LDFLAGS' => "$(inherited) \"#{library}\"")
end
