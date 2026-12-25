namespace Ugt
{
    internal static class Cyrillic
    {
        public const uint First = 0x400, Last = 0x45F;

        public static bool IsIn(string text)
        {
            if (text == null) return false;
            foreach (var letter in text)
                if (letter >= First && letter <= Last) return true;
            return false;
        }
    }
}
