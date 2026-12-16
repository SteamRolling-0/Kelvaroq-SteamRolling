// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Media3D;

namespace Kelvaroq {
internal sealed class SetupK3D {
    static readonly Point[] Outline = {
        new Point(941,179), new Point(684,179), new Point(425,405), new Point(496,179), new Point(292,179), new Point(82,842), new Point(274,842),
        new Point(336,671), new Point(271,610), new Point(529,539), new Point(384,703), new Point(527,845), new Point(825,845), new Point(547,537) };
    const double Depth = 0.26;

    internal readonly Viewport3D View;
    readonly AxisAngleRotation3D yaw = new AxisAngleRotation3D(new Vector3D(0,1,0),0), pitch = new AxisAngleRotation3D(new Vector3D(1,0,0),0);
    readonly ScaleTransform3D scale = new ScaleTransform3D(1,1,1);
    readonly GradientStop litTop, litEdge, dimEdge;
    readonly PointLight glint;
    readonly DirectionalLight key;

    internal static bool Available {
        get {
            try { return (RenderCapability.Tier >> 16) >= 2 && SystemParameters.ClientAreaAnimation; }
            catch (Exception) { return false; }
        }
    }

    internal SetupK3D(double size) {
        View = new Viewport3D { Width = size, Height = size, ClipToBounds = false, IsHitTestVisible = false };
        View.Camera = new PerspectiveCamera(new Point3D(0,0,4.6),new Vector3D(0,0,-1),new Vector3D(0,1,0),30);
        var scene = new Model3DGroup();
        scene.Children.Add(new AmbientLight(Color.FromRgb(0x2A,0x33,0x3A)));
        key = new DirectionalLight(Color.FromRgb(0xC4,0xCC,0xD0),new Vector3D(-0.45,-0.55,-1));
        scene.Children.Add(key);
        scene.Children.Add(new DirectionalLight(Color.FromRgb(0x2E,0x7A,0x66),new Vector3D(0.8,0.3,-0.4)));
        scene.Children.Add(new DirectionalLight(Color.FromRgb(0x30,0x2A,0x55),new Vector3D(0.1,0.9,0.4)));
        glint = new PointLight(Color.FromRgb(0,0,0),new Point3D(-3,0.8,1.6)) { Range = 6, ConstantAttenuation = 0.6, LinearAttenuation = 0.25 };
        scene.Children.Add(glint);

        var fill = new LinearGradientBrush { StartPoint = new Point(0,1), EndPoint = new Point(0,0), ColorInterpolationMode = ColorInterpolationMode.SRgbLinearInterpolation };
        fill.GradientStops.Add(new GradientStop(Color.FromRgb(0x5E,0xE0,0x86),0));
        litTop = new GradientStop(Color.FromRgb(0xA8,0xF7,0xB6),1);
        litEdge = new GradientStop(Color.FromRgb(0x9C,0xF2,0xAC),1);
        dimEdge = new GradientStop(Color.FromRgb(0x1C,0x3A,0x2C),1);
        fill.GradientStops.Add(litEdge); fill.GradientStops.Add(dimEdge);
        var dimTop = new GradientStop(Color.FromRgb(0x22,0x44,0x36),1); fill.GradientStops.Add(dimTop);
        fill.GradientStops.Add(litTop);
        var front = new MaterialGroup();
        front.Children.Add(new DiffuseMaterial(fill));
        front.Children.Add(new SpecularMaterial(new SolidColorBrush(Color.FromArgb(150,255,255,255)),70));
        front.Children.Add(new EmissiveMaterial(new SolidColorBrush(Color.FromArgb(40,0x8F,0xF5,0x9D))));
        var sides = new MaterialGroup();
        var sideBrush = new LinearGradientBrush(Color.FromRgb(0x1F,0x8F,0x6A),Color.FromRgb(0x2F,0xC4,0x8C),90);
        sides.Children.Add(new DiffuseMaterial(sideBrush));
        sides.Children.Add(new SpecularMaterial(new SolidColorBrush(Color.FromArgb(200,255,255,255)),30));
        sides.Children.Add(new EmissiveMaterial(new SolidColorBrush(Color.FromArgb(28,0x4C,0xD6,0xC1))));

        MeshGeometry3D frontMesh, sideMesh;
        Mesh(out frontMesh,out sideMesh);
        var k = new Model3DGroup();
        k.Children.Add(new GeometryModel3D(frontMesh,front) { BackMaterial = sides });
        k.Children.Add(new GeometryModel3D(sideMesh,sides) { BackMaterial = sides });
        var turn = new Transform3DGroup();
        turn.Children.Add(scale);
        turn.Children.Add(new RotateTransform3D(pitch));
        turn.Children.Add(new RotateTransform3D(yaw));
        k.Transform = turn;
        scene.Children.Add(k);
        View.Children.Add(new ModelVisual3D { Content = scene });
        topStop = dimTop;
        Fill(1);
    }
    readonly GradientStop topStop;

    internal void Fill(double fraction) {
        double f = Math.Max(0,Math.Min(1,fraction));
        litEdge.Offset = f; dimEdge.Offset = Math.Min(1,f + 0.002);
        topStop.Offset = f >= 0.999 ? 1 : 0.999;
        dimEdge.Color = f >= 0.999 ? litTop.Color : Color.FromRgb(0x1C,0x3A,0x2C);
        topStop.Color = f >= 0.999 ? litTop.Color : Color.FromRgb(0x22,0x44,0x36);
    }
    internal void Pose(double turn,double tilt,double size,double? glintAt,double strength = 1) {
        yaw.BeginAnimation(AxisAngleRotation3D.AngleProperty,null); pitch.BeginAnimation(AxisAngleRotation3D.AngleProperty,null);
        yaw.Angle = turn; pitch.Angle = tilt;
        scale.ScaleX = scale.ScaleY = scale.ScaleZ = size;
        byte level = (byte)(255 * Math.Max(0,Math.Min(1,strength)));
        glint.BeginAnimation(PointLight.ColorProperty,null); glint.BeginAnimation(PointLight.PositionProperty,null);
        glint.Color = glintAt.HasValue ? Color.FromRgb(level,level,level) : Color.FromRgb(0,0,0);
        if (glintAt.HasValue) glint.Position = new Point3D(glintAt.Value * 2.6,0.7,1.5);
    }

    static IEasingFunction Out { get { return new CubicEase { EasingMode = EasingMode.EaseOut }; } }
    static void Run(Animatable target,DependencyProperty property,double from,double to,int ms,int delay,IEasingFunction ease) {
        target.BeginAnimation(property,new DoubleAnimation(from,to,TimeSpan.FromMilliseconds(ms)) { BeginTime = TimeSpan.FromMilliseconds(delay), EasingFunction = ease });
    }
    internal void Reveal() {
        Run(yaw,AxisAngleRotation3D.AngleProperty,-78,0,1500,0,new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.3 });
        Run(pitch,AxisAngleRotation3D.AngleProperty,22,0,1300,0,Out);
        Run(scale,ScaleTransform3D.ScaleXProperty,0.62,1,1200,0,Out); Run(scale,ScaleTransform3D.ScaleYProperty,0.62,1,1200,0,Out); Run(scale,ScaleTransform3D.ScaleZProperty,0.62,1,1200,0,Out);
        Sweep(950,900);
    }
    internal void Sweep(int delay,int ms) {
        glint.BeginAnimation(PointLight.PositionProperty,new Point3DAnimation(new Point3D(-2.8,0.7,1.5),new Point3D(2.8,0.7,1.5),TimeSpan.FromMilliseconds(ms)) {
            BeginTime = TimeSpan.FromMilliseconds(delay), EasingFunction = new SineEase { EasingMode = EasingMode.EaseInOut } });
        glint.BeginAnimation(PointLight.ColorProperty,new ColorAnimationUsingKeyFrames {
            BeginTime = TimeSpan.FromMilliseconds(delay),
            KeyFrames = { new LinearColorKeyFrame(Colors.Black,KeyTime.FromTimeSpan(TimeSpan.Zero)), new LinearColorKeyFrame(Colors.White,KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(ms * 0.3))),
                          new LinearColorKeyFrame(Colors.White,KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(ms * 0.7))), new LinearColorKeyFrame(Colors.Black,KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(ms))) } });
    }
    internal void Spin(double seconds) {
        pitch.BeginAnimation(AxisAngleRotation3D.AngleProperty,null); pitch.Angle = 6;
        yaw.BeginAnimation(AxisAngleRotation3D.AngleProperty,new DoubleAnimation(0,360,TimeSpan.FromSeconds(seconds)) { RepeatBehavior = RepeatBehavior.Forever });
    }
    internal void Celebrate() {
        Run(yaw,AxisAngleRotation3D.AngleProperty,-180,0,1300,0,new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.25 });
        Run(scale,ScaleTransform3D.ScaleXProperty,0.8,1,900,0,Out); Run(scale,ScaleTransform3D.ScaleYProperty,0.8,1,900,0,Out); Run(scale,ScaleTransform3D.ScaleZProperty,0.8,1,900,0,Out);
        Sweep(700,800);
    }

    static void Mesh(out MeshGeometry3D front,out MeshGeometry3D sides) {
        var p = new List<Point>();
        foreach (var q in Outline) p.Add(new Point((q.X - 511.5) / 512.0,-(q.Y - 512.0) / 512.0));
        double area = 0;
        for (int i = 0; i < p.Count; i++) { var a = p[i]; var b = p[(i + 1) % p.Count]; area += a.X * b.Y - b.X * a.Y; }
        if (area < 0) p.Reverse();
        var triangles = EarClip(p);
        double zf = Depth / 2, zb = -Depth / 2;
        front = new MeshGeometry3D();
        foreach (var q in p) {
            front.Positions.Add(new Point3D(q.X,q.Y,zf)); front.Normals.Add(new Vector3D(0,0,1));
            front.TextureCoordinates.Add(new Point((q.X + 1) / 2,1 - (q.Y + 1) / 2));
        }
        foreach (int i in triangles) front.TriangleIndices.Add(i);
        sides = new MeshGeometry3D();
        foreach (var q in p) { sides.Positions.Add(new Point3D(q.X,q.Y,zb)); sides.Normals.Add(new Vector3D(0,0,-1)); }
        for (int t = 0; t < triangles.Count; t += 3) { sides.TriangleIndices.Add(triangles[t]); sides.TriangleIndices.Add(triangles[t + 2]); sides.TriangleIndices.Add(triangles[t + 1]); }
        for (int i = 0; i < p.Count; i++) {
            var a = p[i]; var b = p[(i + 1) % p.Count];
            var n = new Vector3D(b.Y - a.Y,-(b.X - a.X),0); n.Normalize();
            int s = sides.Positions.Count;
            sides.Positions.Add(new Point3D(a.X,a.Y,zf)); sides.Positions.Add(new Point3D(b.X,b.Y,zf));
            sides.Positions.Add(new Point3D(b.X,b.Y,zb)); sides.Positions.Add(new Point3D(a.X,a.Y,zb));
            for (int k = 0; k < 4; k++) sides.Normals.Add(n);
            sides.TriangleIndices.Add(s); sides.TriangleIndices.Add(s + 3); sides.TriangleIndices.Add(s + 2);
            sides.TriangleIndices.Add(s); sides.TriangleIndices.Add(s + 2); sides.TriangleIndices.Add(s + 1);
        }
        front.Freeze(); sides.Freeze();
    }
    static List<int> EarClip(List<Point> p) {
        var left = new List<int>(); for (int i = 0; i < p.Count; i++) left.Add(i);
        var result = new List<int>();
        int guard = 0;
        while (left.Count > 3 && guard++ < 10000) {
            bool clipped = false;
            for (int i = 0; i < left.Count; i++) {
                int ia = left[(i + left.Count - 1) % left.Count], ib = left[i], ic = left[(i + 1) % left.Count];
                Point a = p[ia], b = p[ib], c = p[ic];
                if ((b.X - a.X) * (c.Y - a.Y) - (b.Y - a.Y) * (c.X - a.X) <= 0) continue;
                bool inside = false;
                foreach (int j in left) {
                    if (j == ia || j == ib || j == ic) continue;
                    if (Inside(p[j],a,b,c)) { inside = true; break; }
                }
                if (inside) continue;
                result.Add(ia); result.Add(ib); result.Add(ic);
                left.RemoveAt(i); clipped = true; break;
            }
            if (!clipped) break;
        }
        if (left.Count == 3) { result.Add(left[0]); result.Add(left[1]); result.Add(left[2]); }
        return result;
    }
    static bool Inside(Point q,Point a,Point b,Point c) {
        double d1 = (q.X - b.X) * (a.Y - b.Y) - (a.X - b.X) * (q.Y - b.Y);
        double d2 = (q.X - c.X) * (b.Y - c.Y) - (b.X - c.X) * (q.Y - c.Y);
        double d3 = (q.X - a.X) * (c.Y - a.Y) - (c.X - a.X) * (q.Y - a.Y);
        bool neg = d1 < 0 || d2 < 0 || d3 < 0, pos = d1 > 0 || d2 > 0 || d3 > 0;
        return !(neg && pos);
    }
}
}
