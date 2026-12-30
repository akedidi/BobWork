require 'xcodeproj'

root = File.expand_path('..', __dir__)
project_path = File.join(root, 'ios', 'BobMobile.xcodeproj')
project = Xcodeproj::Project.open(project_path)
app = project.targets.find { |target| target.name == 'BobMobile' }
raise 'BobMobile target missing; run Expo prebuild first.' unless app

target = project.targets.find { |item| item.name == 'BobMobileUITests' }
unless target
  target = project.new_target(:ui_test_bundle, 'BobMobileUITests', :ios, '16.4')
  target.add_dependency(app)
  group = project.new_group('BobMobileUITests', '../tests/ios')
  target.source_build_phase.add_file_reference(group.new_file('BobMobileUITests.swift'))
end
target.build_configurations.each do |configuration|
  configuration.build_settings.merge!({
    'SWIFT_VERSION' => '5.0', 'GENERATE_INFOPLIST_FILE' => 'YES',
    'PRODUCT_NAME' => 'BobMobileUITests', 'PRODUCT_MODULE_NAME' => 'BobMobileUITests',
    'PRODUCT_BUNDLE_IDENTIFIER' => 'com.bobwork.mobile.UITests',
    'TEST_TARGET_NAME' => 'BobMobile', 'TARGETED_DEVICE_FAMILY' => '1,2',
    'CODE_SIGN_STYLE' => 'Automatic', 'IPHONEOS_DEPLOYMENT_TARGET' => '16.4'
  })
end
project.save
scheme = Xcodeproj::XCScheme.new
scheme.add_build_target(app)
scheme.add_test_target(target)
scheme.set_launch_target(app)
scheme.test_action.build_configuration = 'Release'
scheme.launch_action.build_configuration = 'Release'
scheme.save_as(project_path, 'BobMobileUITests', true)
puts 'Prepared BobMobileUITests scheme.'
