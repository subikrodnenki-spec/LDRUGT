// Исправление для 32-разрядных игр на IL2CPP.
//
// Il2CppInterop, часть BepInEx, считает поле `cctor_thread` в описании класса
// восьмибайтным. В 32-разрядных играх на новых версиях Unity оно занимает
// четыре байта, поэтому всё, что лежит после него, читается со сдвигом, и ни
// один мод не запускается («Base class Il2CppSystem.Object is value type»).
//
// Нужен ли сдвиг, проверяется в самой игре: признаки класса, прочитанные из
// памяти, сравниваются с теми, что сообщает игра.
using System;
using System.Reflection;
using System.Runtime.InteropServices;
using BepInEx.Logging;
using BepInEx.Preloader.Core.Patching;
using Il2CppInterop.Runtime;
using Il2CppInterop.Runtime.Runtime;
using Il2CppInterop.Runtime.Runtime.VersionSpecific.Class;
using Il2CppInterop.Runtime.Runtime.VersionSpecific.Type;

namespace Ugt
{
    [PatcherPluginInfo("ugt.x86", "UGT x86", "1.0.0")]
    public class ShortFields : BasePatcher
    {
        static ManualLogSource log;

        public override void Initialize()
        {
            if (IntPtr.Size != 4) return;
            log = Log;
            // К этому времени BepInEx уже выбрал описание классов для версии Unity.
            try
            {
                var field = Array.Find(
                    typeof(UnityVersionHandler).GetFields(BindingFlags.Static | BindingFlags.NonPublic),
                    candidate => candidate.FieldType == typeof(INativeClassStructHandler));
                field.SetValue(null, new Handler((INativeClassStructHandler)field.GetValue(null)));
            }
            catch (Exception error)
            {
                log.LogError(error);
            }
        }

        unsafe class Handler : INativeClassStructHandler
        {
            readonly INativeClassStructHandler inner;
            /// Где в описании заканчиваются поля; -1, пока это не известно.
            static int table = -1;
            static bool isChecked;

            public Handler(INativeClassStructHandler inner) { this.inner = inner; }

            public int Size => inner.Size;

            public INativeClassStruct CreateNewStruct(int slots) => Shift(inner.CreateNewStruct(slots));

            public INativeClassStruct Wrap(Il2CppClass* pointer)
            {
                var plain = inner.Wrap(pointer);
                if (plain == null) return null;
                if (!isChecked) Check(plain);
                return Shift(plain);
            }

            INativeClassStruct Shift(INativeClassStruct plain) =>
                table < 0 ? plain : new Shifted(plain, inner.Wrap((Il2CppClass*)(plain.Pointer - 4)), table);

            void Check(INativeClassStruct plain)
            {
    
                var flags = (uint)IL2CPP.il2cpp_class_get_flags(plain.Pointer);
                var asIs = (uint)plain.Flags;
                var shifted = (uint)inner.Wrap((Il2CppClass*)(plain.Pointer - 4)).Flags;
                if (asIs == shifted || flags != asIs && flags != shifted) return;
                isChecked = true;
                if (flags != shifted) return;
                var type = Array.Find(inner.GetType().GetNestedTypes(BindingFlags.NonPublic),
                    nested => nested.Name.StartsWith("Il2CppClass_"));
                var fields = type.GetFields(BindingFlags.Instance | BindingFlags.Public);
                var last = Marshal.OffsetOf(type, fields[fields.Length - 1].Name).ToInt32() - 4;
                table = last / 4 * 4 + 4;
                log.LogInfo("поля класса сдвинуты на 4 байта, таблица методов на " + table);
            }
        }

        /// До `cctor_thread` поля на своих местах, после него ближе на 4 байта.
        unsafe class Shifted : INativeClassStruct
        {
            readonly INativeClassStruct head, tail;
            readonly int table;

            public Shifted(INativeClassStruct head, INativeClassStruct tail, int table)
            {
                this.head = head;
                this.tail = tail;
                this.table = table;
            }

            public nint Pointer => head.Pointer;
            public VirtualInvokeData* VTable => (VirtualInvokeData*)(head.Pointer + table);
            public Il2CppClass* ClassPointer => head.ClassPointer;
            public INativeTypeStruct ByValArg => head.ByValArg;
            public INativeTypeStruct ThisArg => head.ThisArg;
            public bool HasCombinedInterfaceData => head.HasCombinedInterfaceData;
            public ref nint Name => ref head.Name;
            public ref nint Namespace => ref head.Namespace;
            public ref Il2CppImage* Image => ref head.Image;
            public ref Il2CppClass* Parent => ref head.Parent;
            public ref Il2CppClass* ElementClass => ref head.ElementClass;
            public ref Il2CppClass* CastClass => ref head.CastClass;
            public ref Il2CppClass* DeclaringType => ref head.DeclaringType;
            public ref Il2CppClass* Class => ref head.Class;
            public ref Il2CppFieldInfo* Fields => ref head.Fields;
            public ref void* StaticFields => ref head.StaticFields;
            public ref Il2CppMethodInfo** Methods => ref head.Methods;
            public ref Il2CppClass** ImplementedInterfaces => ref head.ImplementedInterfaces;
            public ref Il2CppRuntimeInterfaceOffsetPair* InterfaceOffsets => ref head.InterfaceOffsets;
            public ref Il2CppRuntimeInterfaceData* Interfaces => ref head.Interfaces;
            public ref Il2CppClass** TypeHierarchy => ref head.TypeHierarchy;
            public bool ValueType { get => head.ValueType; set => head.ValueType = value; }

            public ref uint InstanceSize => ref tail.InstanceSize;
            public ref ushort VTableCount => ref tail.VTableCount;
            public ref ushort InterfaceCount => ref tail.InterfaceCount;
            public ref ushort InterfaceOffsetsCount => ref tail.InterfaceOffsetsCount;
            public ref byte TypeHierarchyDepth => ref tail.TypeHierarchyDepth;
            public ref byte MinimumAlignment => ref tail.MinimumAlignment;
            public ref int NativeSize => ref tail.NativeSize;
            public ref uint ActualSize => ref tail.ActualSize;
            public ref ushort MethodCount => ref tail.MethodCount;
            public ref ushort FieldCount => ref tail.FieldCount;
            public ref Il2CppClassAttributes Flags => ref tail.Flags;
            public ref uint StaticFieldsSize => ref tail.StaticFieldsSize;
            public bool Initialized { get => tail.Initialized; set => tail.Initialized = value; }
            public bool EnumType { get => tail.EnumType; set => tail.EnumType = value; }
            public bool IsGeneric { get => tail.IsGeneric; set => tail.IsGeneric = value; }
            public bool HasReferences { get => tail.HasReferences; set => tail.HasReferences = value; }
            public bool SizeInited { get => tail.SizeInited; set => tail.SizeInited = value; }
            public bool HasFinalize { get => tail.HasFinalize; set => tail.HasFinalize = value; }
            public bool IsVtableInitialized { get => tail.IsVtableInitialized; set => tail.IsVtableInitialized = value; }
            public bool InitializedAndNoError { get => tail.InitializedAndNoError; set => tail.InitializedAndNoError = value; }
        }
    }
}
