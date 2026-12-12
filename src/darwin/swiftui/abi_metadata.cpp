#include "abi_metadata.hpp"
#include "darwin/swift_values.hpp"
#include "darwin/swift_runtime.hpp"

#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <utility>

namespace finn::darwin::swiftui {
namespace {

std::mutex& registry_mutex() {
    static std::mutex m;
    return m;
}

struct Registry {
    std::unordered_map<std::string, const void*> by_mangled;
    std::unordered_map<std::string, const void*> by_demangled;
    std::unordered_map<std::string, const SwiftNominalTypeDescriptor*> nominals;
    std::unordered_map<std::string, const SwiftWitnessTable*> witnesses;
    std::unordered_map<std::string, const SwiftConformanceRecord*> conformances;
};

Registry& registry() {
    static Registry r;
    return r;
}

// ---------------------------------------------------------------------------
// Value witness slots for our opaque view representation.
//
// The representation is process-lifetime and immutable once constructed: the
// constructors in views_and_scene.cpp capture view content into a stable tree
// and the compiled SwiftUI body getters only shuffle opaque field bytes around.
// Copy/destroy of such an immutable token is therefore a no-op; the token's
// lifetime is owned by the view tree, not by Swift ARC.
// ---------------------------------------------------------------------------
void opaque_noop(void*, void*, const void*) {}
void opaque_noop2(void*) {}

SwiftValueWitnessTable make_opaque_vwt() {
    SwiftValueWitnessTable vwt{};
    vwt.destroy = reinterpret_cast<void*>(&opaque_noop2);
    vwt.initializeWithCopy = reinterpret_cast<void*>(&opaque_noop);
    vwt.assignWithCopy = reinterpret_cast<void*>(&opaque_noop);
    vwt.initializeWithTake = reinterpret_cast<void*>(&opaque_noop);
    vwt.assignWithTake = reinterpret_cast<void*>(&opaque_noop);
    vwt.deinitialize = reinterpret_cast<void*>(&opaque_noop2);
    vwt.initializeBufferWithCopy = reinterpret_cast<void*>(&opaque_noop);
    vwt.initializeBufferWithTake = reinterpret_cast<void*>(&opaque_noop);
    vwt.size = reinterpret_cast<void*>(std::uintptr_t{24});
    vwt.stride = reinterpret_cast<void*>(std::uintptr_t{32});
    vwt.flags = 0;  // inline value buffer (no heap storage)
    // +0x40 (size, above) is consumed by compiled SwiftUI body getters as a
    // stack-reservation byte count (they round it up and subtract from SP),
    // not as a function pointer.  A small value keeps their opaque
    // temporary framed correctly.
    vwt.extraInhabitant = reinterpret_cast<void*>(std::uintptr_t{32});
    return vwt;
}

const SwiftValueWitnessTable& opaque_vwt() {
    static const SwiftValueWitnessTable v = make_opaque_vwt();
    return v;
}

// Build a nominal descriptor whose `name` field points at an embedded C string
// using Swift's relative-direct-pointer convention.
struct DescriptorBlock {
    SwiftNominalTypeDescriptor desc;
    char name[80];
};

SwiftNominalTypeDescriptor* make_nominal(const char* mangled, unsigned kind) {
    auto* block = static_cast<DescriptorBlock*>(std::calloc(1, sizeof(DescriptorBlock)));
    if (!block) return nullptr;
    std::strncpy(block->name, mangled, sizeof(block->name) - 1);
    block->desc.flags = (kind & 0x3u) | 0x80u;  // Swift 5 nominal descriptor version
    // Relative pointer is measured from the address of the field itself.
    block->desc.name = static_cast<RelativePointer>(
        reinterpret_cast<char*>(block->name) - reinterpret_cast<char*>(&block->desc.name));
    block->desc.parent = 0;
    block->desc.accessFunctions = 0;
    block->desc.fields = 0;
    block->desc.genericParams = 0;
    return &block->desc;
}

// A metadata box per nominal type: VWT at -8, field offsets at +0x2c/+0x30.
SwiftMetadataBox* make_metadata(const SwiftNominalTypeDescriptor* desc,
                                std::int32_t field0, std::int32_t field1) {
    auto* box = static_cast<SwiftMetadataBox*>(std::calloc(1, sizeof(SwiftMetadataBox)));
    if (!box) return nullptr;
    box->vwt = &opaque_vwt();
    box->meta.kind = static_cast<std::uintptr_t>(MetadataKind::Struct);
    box->meta.desc = desc;
    box->meta.fieldOffset0 = field0;
    box->meta.fieldOffset1 = field1;
    box->meta.fieldOffset2 = 0;
    box->meta.fieldOffset3 = 0;
    return box;
}

struct SymbolSpec {
    const char* symbol;
    const char* demangled;
    const char* mangled_name;
    unsigned nominal_kind;
    std::int32_t field0;
    std::int32_t field1;
    bool is_protocol;
    bool is_witness;
};

// Every exported `Mn`, `Mp` and WP symbol required by a minimal SwiftUI app.
// The field offsets reproduce the layouts the compiler baked into the binary
// (VStack alignment at 0..0x10, content at 0x18; TupleView elements at 0 and
// 0x18; Text at 0..0x20).
const SymbolSpec kSpecs[] = {
    {"_$s7SwiftUI4ViewMp", "SwiftUI.View", "$s7SwiftUI4ViewMp", 1, 0, 0, true, false},
    {"_$s7SwiftUI3AppMp", "SwiftUI.App", "$s7SwiftUI3AppMp", 1, 0, 0, true, false},
    {"_$s7SwiftUI5SceneMp", "SwiftUI.Scene", "$s7SwiftUI5SceneMp", 1, 0, 0, true, false},

    {"_$s7SwiftUI11WindowGroupVMn", "SwiftUI.WindowGroup", "$s7SwiftUI11WindowGroupV", 1, 24, 0, false, false},
    {"_$s7SwiftUI13_VStackLayoutVMn", "SwiftUI._VStackLayout", "$s7SwiftUI13_VStackLayoutV", 1, 0, 0, false, false},
    {"_$s7SwiftUI13_VariadicViewO4TreeVMn", "SwiftUI.VariadicView.Tree", "$s7SwiftUI13_VariadicViewO4TreeV", 2, 0, 0, false, false},
    {"_$s7SwiftUI4TextVMn", "SwiftUI.Text", "$s7SwiftUI4TextV", 1, 0, 24, false, false},
    {"_$s7SwiftUI6ButtonVMn", "SwiftUI.Button", "$s7SwiftUI6ButtonV", 1, 0, 0, false, false},
    {"_$s7SwiftUI6VStackVMn", "SwiftUI.VStack", "$s7SwiftUI6VStackV", 1, 24, 0, false, false},
    {"_$s7SwiftUI9TupleViewVMn", "SwiftUI.TupleView", "$s7SwiftUI9TupleViewV", 1, 0, 24, false, false},
    {"_$sSSN", "Swift.String", "$sSSN", 1, 0, 0, false, false},
    {"_$sSiN", "Swift.Int", "$sSiN", 1, 0, 0, false, false},
    {"_$sSuN", "Swift.UInt", "$sSuN", 1, 0, 0, false, false},
    {"_$sSbN", "Swift.Bool", "$sSbN", 1, 0, 0, false, false},
    {"_$sSdN", "Swift.Double", "$sSdN", 1, 0, 0, false, false},
    {"_$sSfN", "Swift.Float", "$sSfN", 1, 0, 0, false, false},
    {"_$ss23_ContiguousArrayStorageCMn", "Swift._ContiguousArrayStorage", "$ss23_ContiguousArrayStorageC", 0, 0, 0, false, false},

    {"_$s10AppIntents010_TransientA11EntityQueryVMn", "AppIntents._Transient", "$s10AppIntents010_TransientA11EntityQueryVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents12IntentDialogVMn", "AppIntents.IntentDialog", "$s10AppIntents12IntentDialogVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents21DisplayRepresentationV5ImageVMn", "AppIntents.DisplayRepresentation.Image", "$s10AppIntents21DisplayRepresentationV5ImageVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents21IntentResultContainerVMn", "AppIntents.IntentResultContainer", "$s10AppIntents21IntentResultContainerVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents22IntentParameterSummaryVMn", "AppIntents.IntentParameterSummary", "$s10AppIntents22IntentParameterSummaryVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents22ParameterSummaryStringV0E13InterpolationVMn", "AppIntents.ParameterSummaryString.", "$s10AppIntents22ParameterSummaryStringV0E13InterpolationVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents22ParameterSummaryStringVMn", "AppIntents.ParameterSummaryString", "$s10AppIntents22ParameterSummaryStringVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents26EmptyResolverSpecificationVMn", "AppIntents.EmptyResolverSpecification", "$s10AppIntents26EmptyResolverSpecificationVMn", 1, 0, 0, false, false},
    {"_$s10AppIntents29ParameterSummaryWhenConditionVMn", "AppIntents.ParameterSummaryWhenCondition", "$s10AppIntents29ParameterSummaryWhenConditionVMn", 1, 0, 0, false, false},
    {"_$s10Foundation12CharacterSetVMn", "Foundation.CharacterSet", "$s10Foundation12CharacterSetVMn", 1, 0, 0, false, false},
    {"_$s10Foundation16AttributedStringV5IndexVMn", "Foundation.AttributedString.Index", "$s10Foundation16AttributedStringV5IndexVMn", 1, 0, 0, false, false},
    {"_$s10Foundation16AttributedStringVMn", "Foundation.AttributedString", "$s10Foundation16AttributedStringVMn", 1, 0, 0, false, false},
    {"_$s10Foundation20PredicateExpressionsO10NilLiteralVMn", "Foundation.PredicateExpressions.NilLiteral", "$s10Foundation20PredicateExpressionsO10NilLiteralVMn", 1, 0, 0, false, false},
    {"_$s10Foundation20PredicateExpressionsO15OptionalFlatMapVMn", "Foundation.PredicateExpressions.OptionalFlatMap", "$s10Foundation20PredicateExpressionsO15OptionalFlatMapVMn", 1, 0, 0, false, false},
    {"_$s10Foundation20PredicateExpressionsO5EqualVMn", "Foundation.PredicateExpressions.Equal", "$s10Foundation20PredicateExpressionsO5EqualVMn", 1, 0, 0, false, false},
    {"_$s10Foundation20PredicateExpressionsO7KeyPathVMn", "Foundation.PredicateExpressions.KeyPath", "$s10Foundation20PredicateExpressionsO7KeyPathVMn", 1, 0, 0, false, false},
    {"_$s10Foundation20PredicateExpressionsO8VariableVMn", "Foundation.PredicateExpressions.Variable", "$s10Foundation20PredicateExpressionsO8VariableVMn", 1, 0, 0, false, false},
    {"_$s10Foundation23LocalizedStringResourceVMn", "Foundation.LocalizedStringResource", "$s10Foundation23LocalizedStringResourceVMn", 1, 0, 0, false, false},
    {"_$s10Foundation8IndexSetVMn", "Foundation.IndexSet", "$s10Foundation8IndexSetVMn", 1, 0, 0, false, false},
    {"_$s10Foundation9PredicateVMn", "Foundation.Predicate", "$s10Foundation9PredicateVMn", 1, 0, 0, false, false},
    {"_$s22UniformTypeIdentifiers6UTTypeVMn", "UniformTypeIdentifiers.UTType", "$s22UniformTypeIdentifiers6UTTypeVMn", 1, 0, 0, false, false},
    {"_$s7Combine10PublishersO3MapVMn", "Combine.Publishers.Map", "$s7Combine10PublishersO3MapVMn", 1, 0, 0, false, false},
    {"_$s7Combine10PublishersO9MergeManyVMn", "Combine.Publishers.MergeMany", "$s7Combine10PublishersO9MergeManyVMn", 1, 0, 0, false, false},
    {"_$s7Combine12AnyPublisherVMn", "Combine.AnyPublisher", "$s7Combine12AnyPublisherVMn", 1, 0, 0, false, false},
    {"_$s7Combine5EmptyVMn", "Combine.Empty", "$s7Combine5EmptyVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI10ButtonRoleVMn", "SwiftUI.ButtonRole", "$s7SwiftUI10ButtonRoleVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI10FocusStateV7BindingVMn", "SwiftUI.FocusState.Binding", "$s7SwiftUI10FocusStateV7BindingVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI10FocusStateVMn", "SwiftUI.FocusState", "$s7SwiftUI10FocusStateVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI10LazyVStackVMn", "SwiftUI.LazyVStack", "$s7SwiftUI10LazyVStackVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI11DragGestureVMn", "SwiftUI.DragGesture", "$s7SwiftUI11DragGestureVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI11EnvironmentVMn", "SwiftUI.Environment", "$s7SwiftUI11EnvironmentVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI11StateObjectVMn", "SwiftUI.StateObject", "$s7SwiftUI11StateObjectVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI12ControlGroupVMn", "SwiftUI.ControlGroup", "$s7SwiftUI12ControlGroupVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI12MenuBarExtraVMn", "SwiftUI.MenuBarExtra", "$s7SwiftUI12MenuBarExtraVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI12ProgressViewVMn", "SwiftUI.ProgressView", "$s7SwiftUI12ProgressViewVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI12_ScaleEffectVMn", "SwiftUI._ScaleEffect", "$s7SwiftUI12_ScaleEffectVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI13DismissActionVMn", "SwiftUI.DismissAction", "$s7SwiftUI13DismissActionVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI13GeometryProxyVMn", "SwiftUI.GeometryProxy", "$s7SwiftUI13GeometryProxyVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI13KeyEquivalentVMn", "SwiftUI.KeyEquivalent", "$s7SwiftUI13KeyEquivalentVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI13_EndedGestureVMn", "SwiftUI._EndedGesture", "$s7SwiftUI13_EndedGestureVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI13_OffsetEffectVMn", "SwiftUI._OffsetEffect", "$s7SwiftUI13_OffsetEffectVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI13_ShadowEffectVMn", "SwiftUI._ShadowEffect", "$s7SwiftUI13_ShadowEffectVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI14FillShapeStyleVMn", "SwiftUI.FillShapeStyle", "$s7SwiftUI14FillShapeStyleVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI14GeometryReaderVMn", "SwiftUI.GeometryReader", "$s7SwiftUI14GeometryReaderVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI14ZIndexTraitKeyVMn", "SwiftUI.ZIndexTraitKey", "$s7SwiftUI14ZIndexTraitKeyVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI14_OpacityEffectVMn", "SwiftUI._OpacityEffect", "$s7SwiftUI14_OpacityEffectVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI15ScrollViewProxyVMn", "SwiftUI.ScrollViewProxy", "$s7SwiftUI15ScrollViewProxyVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI15_ChangedGestureVMn", "SwiftUI._ChangedGesture", "$s7SwiftUI15_ChangedGestureVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI16KeyboardShortcutVMn", "SwiftUI.KeyboardShortcut", "$s7SwiftUI16KeyboardShortcutVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI16ScrollViewReaderVMn", "SwiftUI.ScrollViewReader", "$s7SwiftUI16ScrollViewReaderVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI17VerticalAlignmentVMn", "SwiftUI.VerticalAlignment", "$s7SwiftUI17VerticalAlignmentVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI18_TaskValueModifierVMn", "SwiftUI._TaskValueModifier", "$s7SwiftUI18_TaskValueModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI19AccessibilityTraitsVMn", "SwiftUI.AccessibilityTraits", "$s7SwiftUI19AccessibilityTraitsVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI19PlainTextFieldStyleVMn", "SwiftUI.PlainTextFieldStyle", "$s7SwiftUI19PlainTextFieldStyleVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI19SymbolRenderingModeVMn", "SwiftUI.SymbolRenderingMode", "$s7SwiftUI19SymbolRenderingModeVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI20_TransactionModifierVMn", "SwiftUI._TransactionModifier", "$s7SwiftUI20_TransactionModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI20_ValueActionModifierVMn", "SwiftUI._ValueActionModifier", "$s7SwiftUI20_ValueActionModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI21_ViewModifier_ContentVMn", "SwiftUI._ViewModifier_Content", "$s7SwiftUI21_ViewModifier_ContentVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI22LayoutPriorityTraitKeyVMn", "SwiftUI.LayoutPriorityTraitKey", "$s7SwiftUI22LayoutPriorityTraitKeyVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI22UnevenRoundedRectangleVMn", "SwiftUI.UnevenRoundedRectangle", "$s7SwiftUI22UnevenRoundedRectangleVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI23_GeometryActionModifierVMn", "SwiftUI._GeometryActionModifier", "$s7SwiftUI23_GeometryActionModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI24_BackgroundShapeModifierVMn", "SwiftUI._BackgroundShapeModifier", "$s7SwiftUI24_BackgroundShapeModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI24_ForegroundStyleModifierVMn", "SwiftUI._ForegroundStyleModifier", "$s7SwiftUI24_ForegroundStyleModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI25_AllowsHitTestingModifierVMn", "SwiftUI._AllowsHitTestingModifier", "$s7SwiftUI25_AllowsHitTestingModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI25_PreferenceActionModifierVMn", "SwiftUI._PreferenceActionModifier", "$s7SwiftUI25_PreferenceActionModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI26NSViewRepresentableContextVMn", "SwiftUI.NSViewRepresentableContext", "$s7SwiftUI26NSViewRepresentableContextVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI26_PreferenceWritingModifierVMn", "SwiftUI._PreferenceWritingModifier", "$s7SwiftUI26_PreferenceWritingModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI28NSApplicationDelegateAdaptorVMn", "SwiftUI.NSApplicationDelegateAdaptor", "$s7SwiftUI28NSApplicationDelegateAdaptorVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI30HierarchicalShapeStyleModifierVMn", "SwiftUI.HierarchicalShapeStyleModifier", "$s7SwiftUI30HierarchicalShapeStyleModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI30_SafeAreaRegionsIgnoringLayoutVMn", "SwiftUI._SafeAreaRegionsIgnoringLayout", "$s7SwiftUI30_SafeAreaRegionsIgnoringLayoutVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI31AccessibilityAttachmentModifierVMn", "SwiftUI.AccessibilityAttachmentModifier", "$s7SwiftUI31AccessibilityAttachmentModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI32_EnvironmentKeyTransformModifierVMn", "SwiftUI._EnvironmentKeyTransformModifier", "$s7SwiftUI32_EnvironmentKeyTransformModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI34_InsettableBackgroundShapeModifierVMn", "SwiftUI._InsettableBackgroundShapeModifier", "$s7SwiftUI34_InsettableBackgroundShapeModifierVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI4LinkVMn", "SwiftUI.Link", "$s7SwiftUI4LinkVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI4ListVMn", "SwiftUI.List", "$s7SwiftUI4ListVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI4TextV9LineStyleVMn", "SwiftUI.Text.LineStyle", "$s7SwiftUI4TextV9LineStyleVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI6IDViewVMn", "SwiftUI.IDView", "$s7SwiftUI6IDViewVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI7StepperVMn", "SwiftUI.Stepper", "$s7SwiftUI7StepperVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI7TabViewVMn", "SwiftUI.TabView", "$s7SwiftUI7TabViewVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI8KeyPressV6PhasesVMn", "SwiftUI.KeyPress.Phases", "$s7SwiftUI8KeyPressV6PhasesVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI8MaterialVMn", "SwiftUI.Material", "$s7SwiftUI8MaterialVMn", 1, 0, 0, false, false},
    {"_$s7SwiftUI9NamespaceVMn", "SwiftUI.Namespace", "$s7SwiftUI9NamespaceVMn", 1, 0, 0, false, false},
    {"_$s9SwiftData15FetchDescriptorVMn", "SwiftData.FetchDescriptor", "$s9SwiftData15FetchDescriptorVMn", 1, 0, 0, false, false},
    {"_$s9SwiftData18ModelConfigurationVMn", "SwiftData.ModelConfiguration", "$s9SwiftData18ModelConfigurationVMn", 1, 0, 0, false, false},
    {"_$s9SwiftData20PersistentIdentifierVMn", "SwiftData.PersistentIdentifier", "$s9SwiftData20PersistentIdentifierVMn", 1, 0, 0, false, false},
    {"_$s9SwiftData6SchemaC16PropertyMetadataVMn", "SwiftData.Schema.PropertyMetadata", "$s9SwiftData6SchemaC16PropertyMetadataVMn", 1, 0, 0, false, false},
    {"_$sSS5IndexVMn", "String.Index", "$sSS5IndexVMn", 1, 0, 0, false, false},
    {"_$sSb10AppIntentsE17IntentDisplayNameVMn", "AppIntents.Bool.IntentDisplayName", "$sSb10AppIntentsE17IntentDisplayNameVMn", 1, 0, 0, false, false},
    {"_$sScS12ContinuationVMn", "Dispatch", "$sScS12ContinuationVMn", 1, 0, 0, false, false},
    {"_$sScS8IteratorVMn", "Dispatch", "$sScS8IteratorVMn", 1, 0, 0, false, false},
    {"_$sSo18OS_dispatch_sourceC8DispatchE15FileSystemEventVMn", "Dispatch.OS_dispatch_source.FileSystemEvent", "$sSo18OS_dispatch_sourceC8DispatchE15FileSystemEventVMn", 1, 0, 0, false, false},
    {"_$sSo7NSEventC6AppKitE10SpecialKeyVMn", "AppKit.NSEvent.SpecialKey", "$sSo7NSEventC6AppKitE10SpecialKeyVMn", 1, 0, 0, false, false},
    {"_$ss10ArraySliceVMn", "Swift.ArraySlice", "$ss10ArraySliceVMn", 1, 0, 0, false, false},
    {"_$ss16IndexingIteratorVMn", "Swift.IndexingIterator", "$ss16IndexingIteratorVMn", 1, 0, 0, false, false},
    {"_$ss16PartialRangeFromVMn", "Swift.PartialRangeFrom", "$ss16PartialRangeFromVMn", 1, 0, 0, false, false},
    {"_$ss19AsyncFilterSequenceV8IteratorVMn", "Swift.AsyncFilterSequence.Iterator", "$ss19AsyncFilterSequenceV8IteratorVMn", 1, 0, 0, false, false},
    {"_$ss19AsyncFilterSequenceVMn", "Swift.AsyncFilterSequence", "$ss19AsyncFilterSequenceVMn", 1, 0, 0, false, false},
    {"_$ss26DefaultStringInterpolationVMn", "Swift.DefaultStringInterpolation", "$ss26DefaultStringInterpolationVMn", 1, 0, 0, false, false},
    {"_$ss4Int8VMn", "Swift.Int8", "$ss4Int8VMn", 1, 0, 0, false, false},
    {"_$ss5Int16VMn", "Swift.Int16", "$ss5Int16VMn", 1, 0, 0, false, false},
    {"_$ss5SliceVMn", "Swift.Slice", "$ss5SliceVMn", 1, 0, 0, false, false},
    {"_$ss6UInt16VMn", "Swift.UInt16", "$ss6UInt16VMn", 1, 0, 0, false, false},
    {"_$ss7UnicodeO6ScalarVMn", "Swift.Unicode.Scalar", "$ss7UnicodeO6ScalarVMn", 1, 0, 0, false, false},
    {"_$sytWV", "Swift.Any", "$syt", 1, 0, 0, false, true},
};

// Associated-type metadata (`Tn`) and generic metadata (`Tl`) records.  These
// are real descriptor objects, keyed so the demangler can resolve them.
// Conformance records (`...Mc`): guests load these as data and pass them
// to _swift_getWitnessTable, which reads the witness-table relative
// pointer at +4.  Every record points at the shared Any witness table,
// the same documented fallback used for the SwiftUI conformances above.
const char* const kConformanceSymbols[] = {
    "_$s10AppIntents010_TransientA11EntityQueryVyxGAA0dE0AAMc",
    "_$s10AppIntents15IntentParameterCyxGAA03AnyC5ValueAAMc",
    "_$s10AppIntents21IntentResultContainerVyxq_q0_q1_GAA0cD0AAMc",
    "_$s10AppIntents21IntentResultContainerVyxq_q0_q1_GAA12ReturnsValueAAMc",
    "_$s10AppIntents22IntentParameterSummaryVyxGAA0dE0AAMc",
    "_$s10AppIntents26EmptyResolverSpecificationVyxGAA0dE0AAMc",
    "_$s10AppIntents29ParameterSummaryWhenConditionVyxq_q0_GAA0cD0AAMc",
    "_$s10Foundation11JSONEncoderC16OutputFormattingVs10SetAlgebraAAMc",
    "_$s10Foundation15AttributeScopesO6AppKitE0dE10AttributesV015BackgroundColorB0OAA19AttributedStringKeyADMc",
    "_$s10Foundation15AttributeScopesO7SwiftUIE0D12UIAttributesV014UnderlineStyleB0OAA19AttributedStringKeyADMc",
    "_$s10Foundation15AttributeScopesO7SwiftUIE0D12UIAttributesV015ForegroundColorB0OAA19AttributedStringKeyADMc",
    "_$s10Foundation15AttributeScopesO7SwiftUIE0D12UIAttributesV04FontB0OAA19AttributedStringKeyADMc",
    "_$s10Foundation16AttributedStringV5IndexVSLAAMc",
    "_$s10Foundation16AttributedStringVAA0bC8ProtocolAAMc",
    "_$s10Foundation16AttributedStringVSHAAMc",
    "_$s10Foundation16AttributedStringVSQAAMc",
    "_$s10Foundation20PredicateExpressionsO10NilLiteralVy_xGAA08StandardB10ExpressionAAMc",
    "_$s10Foundation20PredicateExpressionsO10NilLiteralVy_xGAA0B10ExpressionAAMc",
    "_$s10Foundation20PredicateExpressionsO15OptionalFlatMapVy_xq_q0_q1_GAA08StandardB10ExpressionA2aGRzAaGR0_rlMc",
    "_$s10Foundation20PredicateExpressionsO15OptionalFlatMapVy_xq_q0_q1_GAA0B10ExpressionAAMc",
    "_$s10Foundation20PredicateExpressionsO5EqualVy_xq_GAA08StandardB10ExpressionA2aGRzAaGR_rlMc",
    "_$s10Foundation20PredicateExpressionsO7KeyPathVy_xq_GAA08StandardB10ExpressionA2aGRzrlMc",
    "_$s10Foundation20PredicateExpressionsO7KeyPathVy_xq_GAA0B10ExpressionAAMc",
    "_$s10Foundation20PredicateExpressionsO8VariableVy_xGAA08StandardB10ExpressionAAMc",
    "_$s10Foundation20PredicateExpressionsO8VariableVy_xGAA0B10ExpressionAAMc",
    "_$s10Foundation24FloatingPointFormatStyleVyxGAA09ParseabledE0AAMc",
    "_$s10Foundation3URLVSEAAMc",
    "_$s10Foundation3URLVSQAAMc",
    "_$s10Foundation3URLVSeAAMc",
    "_$s10Foundation3URLVs23CustomStringConvertibleAAMc",
    "_$s10Foundation4DataVSEAAMc",
    "_$s10Foundation4DataVSeAAMc",
    "_$s10Foundation4DateVSEAAMc",
    "_$s10Foundation4DateVSHAAMc",
    "_$s10Foundation4DateVSLAAMc",
    "_$s10Foundation4DateVSeAAMc",
    "_$s10Foundation4UUIDVSHAAMc",
    "_$s10Foundation4UUIDVSQAAMc",
    "_$s10Foundation4UUIDVs23CustomStringConvertibleAAMc",
    "_$s10Foundation8IndexSetVSQAAMc",
    "_$s10Foundation8IndexSetVSTAAMc",
    "_$s12CoreGraphics7CGFloatVSEAAMc",
    "_$s12CoreGraphics7CGFloatVSQAAMc",
    "_$s12CoreGraphics7CGFloatVSeAAMc",
    "_$s7Combine10PublishersO3MapVy_xq_GAA9PublisherAAMc",
    "_$s7Combine10PublishersO9MergeManyVy_xGAA9PublisherAAMc",
    "_$s7Combine12AnyPublisherVyxq_GAA0C0AAMc",
    "_$s7Combine5EmptyVyxq_GAA9PublisherAAMc",
    "_$s7SwiftUI10LazyVStackVyxGAA4ViewAAMc",
    "_$s7SwiftUI10ScenePhaseOSQAAMc",
    "_$s7SwiftUI10ScrollViewVyxGAA0D0AAMc",
    "_$s7SwiftUI11DragGestureV5ValueVSQAAMc",
    "_$s7SwiftUI11DragGestureVAA0D0AAMc",
    "_$s7SwiftUI11StateObjectVyxGAA15DynamicPropertyAAMc",
    "_$s7SwiftUI12ControlGroupVyxGAA4ViewAAMc",
    "_$s7SwiftUI12MenuBarExtraVyxq_GAA5SceneAAMc",
    "_$s7SwiftUI12_FrameLayoutVAA12ViewModifierAAMc",
    "_$s7SwiftUI13_EndedGestureVyxGAA0D0AAMc",
    "_$s7SwiftUI13_TaskModifierVAA04ViewD0AAMc",
    "_$s7SwiftUI14GeometryReaderVyxGAA4ViewAAMc",
    "_$s7SwiftUI14_PaddingLayoutVAA12ViewModifierAAMc",
    "_$s7SwiftUI15_ChangedGestureVyxGAA0D0AAMc",
    "_$s7SwiftUI16ScrollViewReaderVyxGAA0D0AAMc",
    "_$s7SwiftUI16_FlexFrameLayoutVAA12ViewModifierAAMc",
    "_$s7SwiftUI18IdentityTransitionVAA0D0AAMc",
    "_$s7SwiftUI18_TaskValueModifierVyxGAA04ViewE0AAMc",
    "_$s7SwiftUI19AccessibilityTraitsVs10SetAlgebraAAMc",
    "_$s7SwiftUI19PlainTextFieldStyleVAA0deF0AAMc",
    "_$s7SwiftUI19_BackgroundModifierVyxGAA04ViewD0AAMc",
    "_$s7SwiftUI20_HoverRegionModifierVAA04ViewE0AAMc",
    "_$s7SwiftUI20_ValueActionModifierVyxGAA04ViewE0AAMc",
    "_$s7SwiftUI21PinnedScrollableViewsVs9OptionSetAAMc",
    "_$s7SwiftUI21_ViewModifier_ContentVyxGAA0C0AAMc",
    "_$s7SwiftUI22HierarchicalShapeStyleVAA0dE0AAMc",
    "_$s7SwiftUI22UnevenRoundedRectangleVAA5ShapeAAMc",
    "_$s7SwiftUI23_GeometryActionModifierVyxGAA04ViewE0AAMc",
    "_$s7SwiftUI24_BackgroundShapeModifierVyxq_GAA04ViewE0AAMc",
    "_$s7SwiftUI24_BackgroundStyleModifierVyxGAA04ViewE0AAMc",
    "_$s7SwiftUI24_ForegroundStyleModifierVyxGAA04ViewE0AAMc",
    "_$s7SwiftUI25_AppearanceActionModifierVAA04ViewE0AAMc",
    "_$s7SwiftUI25_PreferenceActionModifierVyxGAA04ViewE0AAMc",
    "_$s7SwiftUI31AccessibilityAttachmentModifierVAA04ViewE0AAMc",
    "_$s7SwiftUI32_EnvironmentKeyTransformModifierVyxGAA04ViewF0AAMc",
    "_$s7SwiftUI34_InsettableBackgroundShapeModifierVyxq_GAA04ViewF0AAMc",
    "_$s7SwiftUI4LinkVyxGAA4ViewAAMc",
    "_$s7SwiftUI4ListVyxq_GAA4ViewAAMc",
    "_$s7SwiftUI4TextVAA4ViewAAMc",
    "_$s7SwiftUI5ColorVAA10ShapeStyleAAMc",
    "_$s7SwiftUI5GroupVyxGAA4ViewA2aERzlMc",
    "_$s7SwiftUI5ImageVAA4ViewAAMc",
    "_$s7SwiftUI6IDViewVyxq_GAA4ViewAAMc",
    "_$s7SwiftUI7BindingVyxGSkAASMRzSkRzlMc",
    "_$s7SwiftUI7BindingVyxGs12IdentifiableAAsAERzlMc",
    "_$s7SwiftUI7DividerVAA4ViewAAMc",
    "_$s7SwiftUI7StepperVyxGAA4ViewAAMc",
    "_$s7SwiftUI7TabViewVyxq_GAA0D0AAMc",
    "_$s7SwiftUI8KeyPressV6PhasesVs10SetAlgebraAAMc",
    "_$s7SwiftUI9EmptyViewVAA0D0AAMc",
    "_$s8Dispatch0A13WorkItemFlagsVs10SetAlgebraAAMc",
    "_$s9SwiftData20PersistentIdentifierVSHAAMc",
    "_$s9SwiftData6SchemaC12RelationshipCAA0C8PropertyAAMc",
    "_$sSDyxq_GSEsSERzSER_rlMc",
    "_$sSDyxq_GSTsMc",
    "_$sSDyxq_GSesSeRzSeR_rlMc",
    "_$sSNyxGSHsSHRzrlMc",
    "_$sSS10AppIntents12_IntentValueAAMc",
    "_$sSSSysMc",
    "_$sSSs7CVarArg10FoundationMc",
    "_$sSayxG9SwiftData22RelationshipCollectionA2B15PersistentModelRzlMc",
    "_$sSayxGSEsSERzlMc",
    "_$sSayxGSKsMc",
    "_$sSayxGSMsMc",
    "_$sSayxGSTsMc",
    "_$sSayxGSesSeRzlMc",
    "_$sSayxGSksMc",
    "_$sSayxGSlsMc",
    "_$sSayxGs14_ArrayProtocolsMc",
    "_$sScMScAsMc",
    "_$sScMs11GlobalActorsMc",
    "_$sScS8IteratorVyx_GScIsMc",
    "_$sScSyxGScisMc",
    "_$sSdSBsMc",
    "_$sSfSBsMc",
    "_$sShyxGSEsSERzrlMc",
    "_$sShyxGSTsMc",
    "_$sShyxGSesSeRzrlMc",
    "_$sShyxGSlsMc",
    "_$sSi7SwiftUI18_FormatSpecifiableAAMc",
    "_$sSiSZsMc",
    "_$sSnyxGSKsSxRzSZ6StrideRpzrlMc",
    "_$sSnyxGSXsMc",
    "_$sSnyxGSksSxRzSZ6StrideRpzrlMc",
    "_$sSnyxGSlsSxRzSZ6StrideRpzrlMc",
    "_$sSo17OS_dispatch_queueC8DispatchE10AttributesVs10SetAlgebraACMc",
    "_$sSo18OS_dispatch_sourceC8DispatchE15FileSystemEventVs10SetAlgebraACMc",
    "_$sSo20NSNotificationCenterC10FoundationE9PublisherV7CombineAdCMc",
    "_$sSo6CGSizeVSE12CoreGraphicsMc",
    "_$sSo6CGSizeVSQ12CoreGraphicsMc",
    "_$sSo6CGSizeVSe12CoreGraphicsMc",
    "_$sSo7CGPointVSE12CoreGraphicsMc",
    "_$sSo7CGPointVSe12CoreGraphicsMc",
    "_$sSo7NSEventC6AppKitE10SpecialKeyVSHACMc",
    "_$sSo7NSEventC6AppKitE10SpecialKeyVSQACMc",
    "_$sSo8NSObjectCSH10ObjectiveCMc",
    "_$sSo9NSRunLoopC7Combine9Scheduler10FoundationMc",
    "_$sSs8UTF8ViewVSTsMc",
    "_$sSsSTsMc",
    "_$sSsSysMc",
    "_$ss10ArraySliceVyxGSTsMc",
    "_$ss10ArraySliceVyxGSksMc",
    "_$ss15ContiguousArrayVyxGSTsMc",
    "_$ss15ContinuousClockV7InstantVs0C8ProtocolsMc",
    "_$ss15ContinuousClockVs0B0sMc",
    "_$ss16IndexingIteratorVyxGStsMc",
    "_$ss16PartialRangeFromVyxGSXsMc",
    "_$ss18EnumeratedSequenceVyxGSTsMc",
    "_$ss5NeverO7SwiftUI4ViewACMc",
    "_$ss5SliceVyxGSKsSKRzrlMc",
    "_$ss5SliceVyxGSksSkRzrlMc",
    "_$ss5SliceVyxGSlsMc",
    "_$sxSg7SwiftUI4ViewA2bCRzlMc",
    "_$sxSgSEsSERzlMc",
    "_$sxSgSHsSHRzlMc",
    "_$sxSgSQsSQRzlMc",
    "_$sxSgSesSeRzlMc",
    "_$sxSgs23ExpressibleByNilLiteralsMc",
};

struct MetadataAccessorSpec {
    const char* symbol;
    const char* demangled;
    const char* mangled_name;
    unsigned nominal_kind;
};

// Type metadata accessors (`...VMa`/`...Ma`): functions returning the
// type's metadata.  Generated from the Maccy/Rectangle diagnose lists;
// trampolines below return each type's metadata box.
const MetadataAccessorSpec kMetadataAccessors[] = {
    {"_$s10AppIntents12IntentDialogVMa", "AppIntents.IntentDialog", "$s10AppIntents12IntentDialogVMa", 1},
    {"_$s10AppIntents21DisplayRepresentationV5ImageVMa", "AppIntents.DisplayRepresentation.Image", "$s10AppIntents21DisplayRepresentationV5ImageVMa", 1},
    {"_$s10AppIntents25TypeDisplayRepresentationVMa", "AppIntents.TypeDisplayRepresentation", "$s10AppIntents25TypeDisplayRepresentationVMa", 1},
    {"_$s10Foundation11JSONEncoderC16OutputFormattingVMa", "Foundation.JSONEncoder.OutputFormatting", "$s10Foundation11JSONEncoderC16OutputFormattingVMa", 1},
    {"_$s10Foundation12URLQueryItemVMa", "Foundation.URLQueryItem", "$s10Foundation12URLQueryItemVMa", 1},
    {"_$s10Foundation13URLComponentsVMa", "Foundation.URLComponents", "$s10Foundation13URLComponentsVMa", 1},
    {"_$s10Foundation16AttributedStringV5IndexVMa", "Foundation.AttributedString.Index", "$s10Foundation16AttributedStringV5IndexVMa", 1},
    {"_$s10Foundation16AttributedStringVMa", "Foundation.AttributedString", "$s10Foundation16AttributedStringVMa", 1},
    {"_$s10Foundation17URLResourceValuesVMa", "Foundation.URLResourceValues", "$s10Foundation17URLResourceValuesVMa", 1},
    {"_$s10Foundation18AttributeContainerVMa", "Foundation.AttributeContainer", "$s10Foundation18AttributeContainerVMa", 1},
    {"_$s10Foundation23LocalizedStringResourceVMa", "Foundation.LocalizedStringResource", "$s10Foundation23LocalizedStringResourceVMa", 1},
    {"_$s10Foundation6LocaleV8LanguageVMa", "Foundation.Locale.Language", "$s10Foundation6LocaleV8LanguageVMa", 1},
    {"_$s10Foundation8IndexSetVMa", "Foundation.IndexSet", "$s10Foundation8IndexSetVMa", 1},
    {"_$s11Observation0A9RegistrarVMa", "Observation.", "$s11Observation0A9RegistrarVMa", 1},
    {"_$s22UniformTypeIdentifiers6UTTypeVMa", "UniformTypeIdentifiers.UTType", "$s22UniformTypeIdentifiers6UTTypeVMa", 1},
    {"_$s2os6LoggerVMa", "os.Logger", "$s2os6LoggerVMa", 1},
    {"_$s7Combine10PublishersO3MapVMa", "Combine.Publishers.Map", "$s7Combine10PublishersO3MapVMa", 1},
    {"_$s7Combine12AnyPublisherVMa", "Combine.AnyPublisher", "$s7Combine12AnyPublisherVMa", 1},
    {"_$s7SwiftUI10ButtonRoleVMa", "SwiftUI.ButtonRole", "$s7SwiftUI10ButtonRoleVMa", 1},
    {"_$s7SwiftUI10LazyVStackVMa", "SwiftUI.LazyVStack", "$s7SwiftUI10LazyVStackVMa", 1},
    {"_$s7SwiftUI11DragGestureV5ValueVMa", "SwiftUI.DragGesture.Value", "$s7SwiftUI11DragGestureV5ValueVMa", 1},
    {"_$s7SwiftUI11DragGestureVMa", "SwiftUI.DragGesture", "$s7SwiftUI11DragGestureVMa", 1},
    {"_$s7SwiftUI11StateObjectVMa", "SwiftUI.StateObject", "$s7SwiftUI11StateObjectVMa", 1},
    {"_$s7SwiftUI12DropProposalVMa", "SwiftUI.DropProposal", "$s7SwiftUI12DropProposalVMa", 1},
    {"_$s7SwiftUI13DismissActionVMa", "SwiftUI.DismissAction", "$s7SwiftUI13DismissActionVMa", 1},
    {"_$s7SwiftUI13GeometryProxyVMa", "SwiftUI.GeometryProxy", "$s7SwiftUI13GeometryProxyVMa", 1},
    {"_$s7SwiftUI13KeyEquivalentVMa", "SwiftUI.KeyEquivalent", "$s7SwiftUI13KeyEquivalentVMa", 1},
    {"_$s7SwiftUI15ScrollViewProxyVMa", "SwiftUI.ScrollViewProxy", "$s7SwiftUI15ScrollViewProxyVMa", 1},
    {"_$s7SwiftUI16KeyboardShortcutV12LocalizationVMa", "SwiftUI.KeyboardShortcut.Localization", "$s7SwiftUI16KeyboardShortcutV12LocalizationVMa", 1},
    {"_$s7SwiftUI16KeyboardShortcutVMa", "SwiftUI.KeyboardShortcut", "$s7SwiftUI16KeyboardShortcutVMa", 1},
    {"_$s7SwiftUI17EnvironmentValuesVMa", "SwiftUI.EnvironmentValues", "$s7SwiftUI17EnvironmentValuesVMa", 1},
    {"_$s7SwiftUI18IdentityTransitionVMa", "SwiftUI.IdentityTransition", "$s7SwiftUI18IdentityTransitionVMa", 1},
    {"_$s7SwiftUI18_TaskValueModifierVMa", "SwiftUI._TaskValueModifier", "$s7SwiftUI18_TaskValueModifierVMa", 1},
    {"_$s7SwiftUI19AccessibilityTraitsVMa", "SwiftUI.AccessibilityTraits", "$s7SwiftUI19AccessibilityTraitsVMa", 1},
    {"_$s7SwiftUI19PlainTextFieldStyleVMa", "SwiftUI.PlainTextFieldStyle", "$s7SwiftUI19PlainTextFieldStyleVMa", 1},
    {"_$s7SwiftUI19SymbolRenderingModeVMa", "SwiftUI.SymbolRenderingMode", "$s7SwiftUI19SymbolRenderingModeVMa", 1},
    {"_$s7SwiftUI19_BackgroundModifierVMa", "SwiftUI._BackgroundModifier", "$s7SwiftUI19_BackgroundModifierVMa", 1},
    {"_$s7SwiftUI20LocalCoordinateSpaceVMa", "SwiftUI.LocalCoordinateSpace", "$s7SwiftUI20LocalCoordinateSpaceVMa", 1},
    {"_$s7SwiftUI21GlobalCoordinateSpaceVMa", "SwiftUI.GlobalCoordinateSpace", "$s7SwiftUI21GlobalCoordinateSpaceVMa", 1},
    {"_$s7SwiftUI21PinnedScrollableViewsVMa", "SwiftUI.PinnedScrollableViews", "$s7SwiftUI21PinnedScrollableViewsVMa", 1},
    {"_$s7SwiftUI21_ViewModifier_ContentVMa", "SwiftUI._ViewModifier_Content", "$s7SwiftUI21_ViewModifier_ContentVMa", 1},
    {"_$s7SwiftUI22ContentMarginPlacementVMa", "SwiftUI.ContentMarginPlacement", "$s7SwiftUI22ContentMarginPlacementVMa", 1},
    {"_$s7SwiftUI22UnevenRoundedRectangleVMa", "SwiftUI.UnevenRoundedRectangle", "$s7SwiftUI22UnevenRoundedRectangleVMa", 1},
    {"_$s7SwiftUI23AccessibilityActionKindVMa", "SwiftUI.AccessibilityActionKind", "$s7SwiftUI23AccessibilityActionKindVMa", 1},
    {"_$s7SwiftUI23_GeometryActionModifierVMa", "SwiftUI._GeometryActionModifier", "$s7SwiftUI23_GeometryActionModifierVMa", 1},
    {"_$s7SwiftUI26AccessibilityChildBehaviorVMa", "SwiftUI.AccessibilityChildBehavior", "$s7SwiftUI26AccessibilityChildBehaviorVMa", 1},
    {"_$s7SwiftUI27AnimationCompletionCriteriaVMa", "SwiftUI.AnimationCompletionCriteria", "$s7SwiftUI27AnimationCompletionCriteriaVMa", 1},
    {"_$s7SwiftUI28NSApplicationDelegateAdaptorVMa", "SwiftUI.NSApplicationDelegateAdaptor", "$s7SwiftUI28NSApplicationDelegateAdaptorVMa", 1},
    {"_$s7SwiftUI31AccessibilityAttachmentModifierVMa", "SwiftUI.AccessibilityAttachmentModifier", "$s7SwiftUI31AccessibilityAttachmentModifierVMa", 1},
    {"_$s7SwiftUI4TextV9DateStyleVMa", "SwiftUI.Text.DateStyle", "$s7SwiftUI4TextV9DateStyleVMa", 1},
    {"_$s7SwiftUI4TextV9LineStyleVMa", "SwiftUI.Text.LineStyle", "$s7SwiftUI4TextV9LineStyleVMa", 1},
    {"_$s7SwiftUI5GroupVMa", "SwiftUI.Group", "$s7SwiftUI5GroupVMa", 1},
    {"_$s7SwiftUI6IDViewVMa", "SwiftUI.IDView", "$s7SwiftUI6IDViewVMa", 1},
    {"_$s7SwiftUI6ToggleVMa", "SwiftUI.Toggle", "$s7SwiftUI6ToggleVMa", 1},
    {"_$s7SwiftUI7BindingVMa", "SwiftUI.Binding", "$s7SwiftUI7BindingVMa", 1},
    {"_$s7SwiftUI7ForEachVMa", "SwiftUI.ForEach", "$s7SwiftUI7ForEachVMa", 1},
    {"_$s7SwiftUI8KeyPressV6PhasesVMa", "SwiftUI.KeyPress.Phases", "$s7SwiftUI8KeyPressV6PhasesVMa", 1},
    {"_$s8Dispatch0A13WorkItemFlagsVMa", "Dispatch.", "$s8Dispatch0A13WorkItemFlagsVMa", 1},
    {"_$s8Dispatch0A3QoSVMa", "Dispatch.", "$s8Dispatch0A3QoSVMa", 1},
    {"_$s8Dispatch0A4TimeVMa", "Dispatch.", "$s8Dispatch0A4TimeVMa", 1},
    {"_$s9SwiftData18ModelConfigurationV16CloudKitDatabaseVMa", "SwiftData.ModelConfiguration.CloudKitDatabase", "$s9SwiftData18ModelConfigurationV16CloudKitDatabaseVMa", 1},
    {"_$s9SwiftData18ModelConfigurationVMa", "SwiftData.ModelConfiguration", "$s9SwiftData18ModelConfigurationVMa", 1},
    {"_$s9SwiftData20PersistentIdentifierVMa", "SwiftData.PersistentIdentifier", "$s9SwiftData20PersistentIdentifierVMa", 1},
    {"_$s9SwiftData6SchemaC16PropertyMetadataVMa", "SwiftData.Schema.PropertyMetadata", "$s9SwiftData6SchemaC16PropertyMetadataVMa", 1},
    {"_$sSS10FoundationE17LocalizationValueV19StringInterpolationVMa", "Foundation.String.LocalizationValue.StringInterpolation", "$sSS10FoundationE17LocalizationValueV19StringInterpolationVMa", 1},
    {"_$sSS10FoundationE17LocalizationValueVMa", "Foundation.String.LocalizationValue", "$sSS10FoundationE17LocalizationValueVMa", 1},
    {"_$sSS10FoundationE8EncodingVMa", "Foundation.String.Encoding", "$sSS10FoundationE8EncodingVMa", 1},
    {"_$sSb10AppIntentsE17IntentDisplayNameVMa", "AppIntents.Bool.IntentDisplayName", "$sSb10AppIntentsE17IntentDisplayNameVMa", 1},
    {"_$sScS12ContinuationVMa", "Dispatch", "$sScS12ContinuationVMa", 1},
    {"_$sScS8IteratorVMa", "Dispatch", "$sScS8IteratorVMa", 1},
    {"_$sSo17OS_dispatch_queueC8DispatchE10AttributesVMa", "Dispatch.OS_dispatch_queue.Attributes", "$sSo17OS_dispatch_queueC8DispatchE10AttributesVMa", 1},
    {"_$sSo18OS_dispatch_sourceC8DispatchE15FileSystemEventVMa", "Dispatch.OS_dispatch_source.FileSystemEvent", "$sSo18OS_dispatch_sourceC8DispatchE15FileSystemEventVMa", 1},
    {"_$sSo20NSNotificationCenterC10FoundationE9PublisherVMa", "Foundation.NSNotificationCenter.Publisher", "$sSo20NSNotificationCenterC10FoundationE9PublisherVMa", 1},
    {"_$sSo7NSEventC6AppKitE10SpecialKeyVMa", "AppKit.NSEvent.SpecialKey", "$sSo7NSEventC6AppKitE10SpecialKeyVMa", 1},
    {"_$sSo9NSRunLoopC10FoundationE16SchedulerOptionsVMa", "Foundation.NSRunLoop.SchedulerOptions", "$sSo9NSRunLoopC10FoundationE16SchedulerOptionsVMa", 1},
    {"_$ss15ContiguousArrayVMa", "Swift.ContiguousArray", "$ss15ContiguousArrayVMa", 1},
    {"_$ss15ContinuousClockV7InstantVMa", "Swift.ContinuousClock.Instant", "$ss15ContinuousClockV7InstantVMa", 1},
    {"_$ss15ContinuousClockVMa", "Swift.ContinuousClock", "$ss15ContinuousClockVMa", 1},
    {"_$ss18EnumeratedSequenceV8IteratorVMa", "Swift.EnumeratedSequence.Iterator", "$ss18EnumeratedSequenceV8IteratorVMa", 1},
    {"_$ss18EnumeratedSequenceVMa", "Swift.EnumeratedSequence", "$ss18EnumeratedSequenceVMa", 1},
    {"_$ss7UnicodeO6ScalarV10PropertiesVMa", "Swift.Unicode.Scalar.Properties", "$ss7UnicodeO6ScalarV10PropertiesVMa", 1},
};

constexpr std::size_t kMaxMetadataAccessors = 160;
const void* g_accessor_metas[kMaxMetadataAccessors] = {};

template <std::size_t I>
const void* metadata_accessor_trampoline() {
    return g_accessor_metas[I];
}

using MetadataAccessorFn = const void* (*)();

template <std::size_t I>
void fill_accessor_entry(MetadataAccessorFn* table) {
    table[I] = &metadata_accessor_trampoline<I>;
}

template <std::size_t... Is>
void fill_accessor_table(MetadataAccessorFn* table, std::index_sequence<Is...>) {
    (fill_accessor_entry<Is>(table), ...);
}

const char* kAssociatedTypeNames[] = {
    "_$s7SwiftUI4ViewP4BodyAC_AaBTn",
    "_$s4Body7SwiftUI4ViewPTl",
    "_$s7SwiftUI3AppP4BodyAC_AA5SceneTn",
    "_$s4Body7SwiftUI3AppPTl",
};

// `Mc` conformance records.  The compiler emits one per concrete conformance;
// the witness table pointer is filled with our opaque witness table.
SwiftConformanceRecord* make_conformance(const SwiftWitnessTable* wt) {
    auto* conformance = static_cast<SwiftConformanceDescriptor*>(
        std::calloc(1, sizeof(SwiftConformanceDescriptor)));
    auto* record = static_cast<SwiftConformanceRecord*>(
        std::calloc(1, sizeof(SwiftConformanceRecord)));
    if (!conformance || !record) return nullptr;
    conformance->witnessTable = static_cast<RelativePointer>(
        reinterpret_cast<const char*>(wt) -
        reinterpret_cast<const char*>(&conformance->witnessTable));
    record->conformance = static_cast<RelativePointer>(
        reinterpret_cast<char*>(conformance) - reinterpret_cast<char*>(&record->conformance));
    record->witnessTable = record->conformance;
    return record;
}

}  // namespace

const SwiftValueWitnessTable* finn_opaque_vwt() { return &opaque_vwt(); }

void register_metadata(const std::string& mangled, const std::string& demangled,
                       const void* metadata) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    registry().by_mangled[mangled] = metadata;
    (void)demangled;
}

void register_nominal(const std::string& demangled,
                      const SwiftNominalTypeDescriptor* descriptor) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    registry().nominals[demangled] = descriptor;
}

void register_witness(const std::string& key, const SwiftWitnessTable* table) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    registry().witnesses[key] = table;
}

void register_conformance(const std::string& key,
                          const SwiftConformanceRecord* record) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    registry().conformances[key] = record;
}

const void* find_metadata_by_mangled(std::string_view mangled) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    auto it = registry().by_mangled.find(std::string(mangled));
    return it == registry().by_mangled.end() ? nullptr : it->second;
}

const void* find_metadata_by_demangled(std::string_view demangled) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    auto it = registry().by_demangled.find(std::string(demangled));
    return it == registry().by_demangled.end() ? nullptr : it->second;
}

const SwiftNominalTypeDescriptor* find_nominal(std::string_view demangled) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    auto it = registry().nominals.find(std::string(demangled));
    return it == registry().nominals.end() ? nullptr : it->second;
}

const SwiftWitnessTable* find_witness(std::string_view key) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    auto it = registry().witnesses.find(std::string(key));
    return it == registry().witnesses.end() ? nullptr : it->second;
}

const SwiftConformanceRecord* find_conformance(std::string_view key) {
    std::lock_guard<std::mutex> lk(registry_mutex());
    auto it = registry().conformances.find(std::string(key));
    return it == registry().conformances.end() ? nullptr : it->second;
}

const std::unordered_map<std::string, const void*>& all_metadata() {
    return registry().by_mangled;
}

static void build_abi_metadata(SymbolTable* table) {
    // The Any witness table.  Its witness slots point at the real no-op
    // operations above, which are correct for our immutable token values.
    auto* any_witness = static_cast<SwiftWitnessTable*>(
        std::calloc(1, sizeof(SwiftWitnessTable)));
    if (!any_witness) return;
    any_witness->witnesses[0] = reinterpret_cast<void*>(&opaque_noop2);
    any_witness->witnesses[1] = reinterpret_cast<void*>(&opaque_noop);
    (*table)["_$sytWV"] = any_witness;
    register_witness("Swift.Any", any_witness);

    // __swiftEmptyArrayStorage: the immortal empty _ContiguousArrayStorage
    // every empty Swift array shares.  Count and capacity at +16/+24 are
    // zero; retain/release of a non-live allocation is ignored by the ARC
    // shims, so the singleton can never be freed.
    (*table)["__swiftEmptyArrayStorage"] = swift_empty_array();

    // __swiftEmptyDictionarySingleton / __swiftEmptySetSingleton: the
    // immortal empty-collection storages Swift shares for empty literals.
    // Guests only store/compare these pointers; count/capacity words are
    // zero, matching the empty storage layout.
    static void* const kEmptyDictionaryStorage = [] {
        return static_cast<void*>(std::calloc(4, sizeof(void*)));
    }();
    static void* const kEmptySetStorage = [] {
        return static_cast<void*>(std::calloc(4, sizeof(void*)));
    }();
    (*table)["__swiftEmptyDictionarySingleton"] = kEmptyDictionaryStorage;
    (*table)["__swiftEmptySetSingleton"] = kEmptySetStorage;

    for (const auto& spec : kSpecs) {
        if (spec.is_witness) continue;  // already registered above
        SwiftNominalTypeDescriptor* desc = make_nominal(spec.mangled_name, spec.nominal_kind);
        if (!desc) continue;
        (*table)[spec.symbol] = desc;
        register_nominal(spec.demangled, desc);

        if (!spec.is_protocol) {
            SwiftMetadataBox* box = make_metadata(desc, spec.field0, spec.field1);
            if (box) {
                // A type's N symbol is the metadata address point. The
                // compiler reads its witnesses one word before that address.
                if (const auto* witnesses = swift_builtin_witnesses(spec.symbol)) {
                    box->vwt = witnesses;
                    (*table)[spec.symbol] = &box->meta;
                }
                register_metadata(spec.mangled_name, spec.demangled, &box->meta);
                register_metadata(spec.symbol, spec.demangled, &box->meta);
                {
                    std::lock_guard<std::mutex> lk(registry_mutex());
                    registry().by_demangled[spec.demangled] = &box->meta;
                }
            }
        }
    }

    // Type metadata accessors: each trampoline returns its type's
    // metadata box (created here alongside its nominal descriptor).
    {
        static MetadataAccessorFn accessor_fns[kMaxMetadataAccessors] = {};
        static const bool accessor_fns_ready = [&] {
            fill_accessor_table(accessor_fns,
                                std::make_index_sequence<kMaxMetadataAccessors>{});
            return true;
        }();
        (void)accessor_fns_ready;
        std::size_t index = 0;
        for (const auto& spec : kMetadataAccessors) {
            if (index >= kMaxMetadataAccessors) break;
            SwiftNominalTypeDescriptor* desc =
                make_nominal(spec.mangled_name, spec.nominal_kind);
            SwiftMetadataBox* box = desc ? make_metadata(desc, 0, 0) : nullptr;
            if (box) {
                g_accessor_metas[index] = &box->meta;
                register_metadata(spec.mangled_name, spec.demangled, &box->meta);
                register_metadata(spec.symbol, spec.demangled, &box->meta);
                std::lock_guard<std::mutex> lk(registry_mutex());
                registry().by_demangled.emplace(spec.demangled, &box->meta);
                registry().nominals.emplace(spec.demangled, desc);
            }
            (*table)[spec.symbol] =
                reinterpret_cast<void*>(accessor_fns[index]);
            ++index;
        }
    }

    // Associated type metadata records — registered as zero-initialised, real
    // descriptor objects keyed by their mangled name so lookup can resolve them.
    for (const char* name : kAssociatedTypeNames) {
        auto* d = make_nominal(name, 1);
        if (d) (*table)[name] = d;
    }

    // Real conformance records for the two concrete conformances the binary
    // imports (WindowGroup: Scene and VStack: View).
    SwiftConformanceRecord* scene_conf = make_conformance(any_witness);
    SwiftConformanceRecord* view_conf = make_conformance(any_witness);
    if (scene_conf) {
        (*table)["_$s7SwiftUI11WindowGroupVyxGAA5SceneAAMc"] = scene_conf;
        register_conformance("SwiftUI.WindowGroup:SwiftUI.Scene", scene_conf);
    }
    if (view_conf) {
        (*table)["_$s7SwiftUI6VStackVyxGAA4ViewAAMc"] = view_conf;
        register_conformance("SwiftUI.VStack:SwiftUI.View", view_conf);
    }

    // Remaining conformance records from the Maccy/Rectangle diagnose
    // lists (data symbols consumed via _swift_getWitnessTable).
    for (const char* symbol : kConformanceSymbols) {
        if (table->count(symbol) != 0) continue;
        SwiftConformanceRecord* record = make_conformance(any_witness);
        if (record) (*table)[symbol] = record;
    }
}

void register_abi_metadata(SymbolTable* table) {
    // A diagnosis and a launch can share one process. Replacing metadata
    // would leak the first table and break the identity of stored values.
    static const SymbolTable shared = [] {
        SymbolTable symbols;
        build_abi_metadata(&symbols);
        return symbols;
    }();
    table->insert(shared.begin(), shared.end());
}

}  // namespace finn::darwin::swiftui
