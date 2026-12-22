Pod::Spec.new do |s|
  s.name = 'VibeConnect'
  s.version = '0.1.0'
  s.summary = 'Vibe Connect native client'
  s.homepage = 'https://github.com/cristonj/Vibe-DAW'
  s.author = 'Vibe'
  s.license = 'Proprietary'
  s.source = { :git => s.homepage + '.git' }
  s.platform = :ios, '16.0'
  s.static_framework = true
  s.dependency 'ExpoModulesCore'
  s.source_files = '*.swift', 'lib/vibe_connect.h'
  s.public_header_files = 'lib/vibe_connect.h'
  s.vendored_libraries = 'lib/libvibe_connect_core.a'
  # iroh reads the system resolver configuration through res_9_ninit and friends.
  s.libraries = 'resolv'
  s.frameworks = 'SystemConfiguration', 'Security', 'CoreFoundation', 'Network'
  s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES' }
end
