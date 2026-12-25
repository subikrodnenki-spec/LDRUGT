// Обращение к тому, что в разных версиях Unity и TextMesh Pro лежит в разных
// библиотеках или скрыто.
using System.Reflection;

namespace Ugt
{
    internal static class Reflect
    {
        private const BindingFlags Any = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;

        public static object Member(object owner, string name)
        {
            if (owner == null) return null;
            var property = owner.GetType().GetProperty(name, BindingFlags.Public | BindingFlags.Instance);
            if (property != null) return property.GetValue(owner, null);
            var field = owner.GetType().GetField(name, BindingFlags.Public | BindingFlags.Instance);
            return field == null ? null : field.GetValue(owner);
        }

        public static float Number(object owner, string name)
        {
            var value = Member(owner, name);
            if (value is float) return (float)value;
            return value is int ? (int)value : 0;
        }

        public static string Text(object owner, string name)
        {
            return Member(owner, name) as string ?? "";
        }

        /// Поле с таким именем, где бы среди предков оно ни было объявлено.
        public static object Hidden(object owner, string name)
        {
            for (var type = owner.GetType(); type != null; type = type.BaseType)
            {
                var field = type.GetField(name, Any | BindingFlags.DeclaredOnly);
                if (field != null) return field.GetValue(owner);
            }
            return null;
        }

        public static bool Set(object owner, string property, string field, object value)
        {
            for (var type = owner.GetType(); type != null; type = type.BaseType)
            {
                var found = type.GetProperty(property, Any | BindingFlags.DeclaredOnly);
                if (found != null && found.GetSetMethod(true) != null)
                {
                    found.SetValue(owner, value, null);
                    return true;
                }
                var hidden = type.GetField(field, Any | BindingFlags.DeclaredOnly);
                if (hidden == null) continue;
                hidden.SetValue(owner, value);
                return true;
            }
            return false;
        }
    }
}
